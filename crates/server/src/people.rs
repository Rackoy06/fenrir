//! Someone in a cast: who they are, what else they have acted in, and which of
//! it is already in the library. Nothing about them is stored.

use crate::api::{NOT_FOUND, Reply, Shared, User};
use crate::metadata::{self, Subject, candidates};
use crate::tmdb::{self, Biography, Client, Kind};
use axum::Json;
use axum::extract::{Query, State};
use fenrir_domain::api::*;
use rusqlite::Connection;
use serde::Deserialize;

/// How much of their other work is shown.
const ELSEWHERE: usize = 40;

#[derive(Deserialize)]
pub(crate) struct Asked {
    item: Option<i64>,
    library: Option<i64>,
    series: Option<String>,
    name: String,
}

pub(crate) async fn person(
    State(app): State<Shared>,
    user: User,
    Query(asked): Query<Asked>,
) -> Reply<Json<PersonPage>> {
    let target = Target {
        item: asked.item,
        library: asked.library,
        series: asked.series,
    };
    // Only someone in the cast of something this user can see.
    let (member, title, kind) = {
        let db = app.db();
        let subject = metadata::subject(&db, &user, &target)?;
        let kind = match subject {
            Subject::Film { .. } => Kind::Movie,
            _ => Kind::Tv,
        };
        // An episode lists its show's cast.
        let of = match subject {
            Subject::Episode {
                library, series, ..
            } => Subject::Show { library, series },
            other => other,
        };
        let shoko = match &of {
            Subject::Show { series, .. } => series.starts_with("shoko:"),
            _ => false,
        };
        let stored = metadata::stored(&db, &of)?;
        let member = stored
            .cast
            .into_iter()
            .find(|p| p.name == asked.name)
            .ok_or(NOT_FOUND)?;
        // Shoko's and TheTVDB's numbers mean nothing to TMDB.
        let title = stored.tmdb_id.filter(|id| *id > 0 && !shoko);
        (member, title, kind)
    };

    // Without TMDB there is still a name, a picture and what is here.
    let told = match metadata::client(&app) {
        Ok(client) => look_up(&client, &member, title, kind)
            .await
            .unwrap_or_default(),
        Err(_) => None,
    };
    let (id, told) = match told {
        Some((id, told)) => (Some(id), told),
        None => (member.id, Biography::default()),
    };

    let db = app.db();
    let mut here = Vec::new();
    let mut have = std::collections::HashSet::new();
    for films in [true, false] {
        let kind = if films { Kind::Movie } else { Kind::Tv };
        for found in candidates(&db, user.id, films)? {
            let shoko = found
                .item
                .series
                .as_deref()
                .is_some_and(|s| s.starts_with("shoko:"));
            let credit = told
                .credits
                .iter()
                .find(|c| !shoko && c.kind == kind && found.id == Some(c.id));
            if let Some(credit) = credit {
                have.insert((films, credit.id));
            } else if !lists(&found.cast, &member.name, id) {
                continue;
            }
            here.push(found.item);
        }
    }
    here.sort_by(|a, b| b.year.cmp(&a.year).then_with(|| a.title.cmp(&b.title)));

    let elsewhere: Vec<Work> = told
        .credits
        .into_iter()
        .filter(|c| !have.contains(&(c.kind == Kind::Movie, c.id)))
        .take(ELSEWHERE)
        .map(|c| Work {
            title: c.title,
            year: c.year,
            role: c.role,
            poster: c.poster,
        })
        .collect();
    let photo = member.photo.or(told.photo);
    {
        // Pictures of things not in the library may be shown too.
        let mut offered = app.offered();
        if offered.len() > 5000 {
            offered.clear();
        }
        offered.extend(elsewhere.iter().filter_map(|w| w.poster.clone()));
        offered.extend(photo.clone());
    }
    let age = match &told.born {
        Some(born) => age(&db, born, told.died.as_deref())?,
        None => None,
    };
    Ok(Json(PersonPage {
        name: member.name,
        biography: told.biography,
        born: told.born,
        died: told.died,
        age,
        birthplace: told.birthplace,
        photo,
        here,
        elsewhere,
    }))
}

/// Finds them at TMDB: by their number, else from the cast of the title they
/// were picked in, which tells namesakes apart, else by name.
async fn look_up(
    client: &Client,
    member: &Person,
    title: Option<i64>,
    kind: Kind,
) -> Result<Option<(i64, Biography)>, tmdb::Error> {
    let mut id = member.id;
    if id.is_none()
        && let Some(title) = title
        && let Some(found) = client.by_id(kind, title).await?
    {
        id = found
            .cast
            .iter()
            .find(|p| p.name == member.name)
            .and_then(|p| p.id);
    }
    if id.is_none() {
        id = client.find_person(&member.name).await?;
    }
    let Some(id) = id else {
        return Ok(None);
    };
    Ok(client.person(id).await?.map(|told| (id, told)))
}

/// Whether a stored cast has them. Where both numbers are known they decide, so
/// a namesake is not taken for them.
fn lists(cast: &str, name: &str, id: Option<i64>) -> bool {
    let cast: Vec<Person> = serde_json::from_str(cast).unwrap_or_default();
    cast.iter().any(|p| match (p.id, id) {
        (Some(theirs), Some(wanted)) => theirs == wanted,
        _ => tmdb::same_name(&p.name, name),
    })
}

/// Whole years from a birthday to today, or to when they died.
fn age(db: &Connection, born: &str, died: Option<&str>) -> rusqlite::Result<Option<i64>> {
    // Dates as 2000-01-31 subtract, digits only, to years then month and day.
    db.query_row(
        "SELECT (CAST(strftime('%Y%m%d', COALESCE(?2, 'now')) AS INTEGER)
             - CAST(strftime('%Y%m%d', ?1) AS INTEGER)) / 10000",
        (born, died),
        |r| r.get(0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ages_count_whole_years() {
        let db = Connection::open_in_memory().unwrap();
        let at = |born, died| age(&db, born, Some(died)).unwrap();
        assert_eq!(at("1980-05-01", "2000-04-30"), Some(19));
        assert_eq!(at("1980-05-01", "2000-05-01"), Some(20));
        assert_eq!(at("unknown", "2000-05-01"), None);
    }

    #[test]
    fn a_namesake_is_not_taken_for_them() {
        let cast = r#"[{"name":"Ann Example","role":"","photo":null,"id":5}]"#;
        assert!(lists(cast, "Ann Example", Some(5)));
        assert!(!lists(cast, "Ann Example", Some(6)));
        assert!(lists(cast, "Example Ann", None));
    }
}
