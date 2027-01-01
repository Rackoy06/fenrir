//! Maps Shoko groups onto series with seasons.
//!
//! Reimplements the rules of `GroupMappingHelper` from ShokoRelay's
//! `shoko-groups` branch (GPL-3.0, natyusha and fork contributors).

use std::collections::{HashMap, HashSet};

pub type Id = u32;

/// Declaration order is the order non-regular types follow regular episodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum EpisodeKind {
    Regular,
    Special,
    Credits,
    Trailer,
    Parody,
    Other,
}

#[derive(Debug, Clone)]
pub struct Episode {
    pub id: Id,
    pub kind: EpisodeKind,
    pub season: Option<u32>,
    pub number: u32,
    pub hidden: bool,
    /// Non-ignored local files.
    pub files: Vec<Id>,
}

#[derive(Debug, Clone)]
pub struct Series {
    pub id: Id,
    /// ISO 8601 date, possibly partial. Unknown sorts last.
    pub air_date: Option<String>,
    pub episodes: Vec<Episode>,
}

#[derive(Debug, Clone)]
pub struct Group {
    pub id: Id,
    pub top_level_id: Id,
    pub main_series_id: Option<Id>,
    /// Every series in this group and its subgroups.
    pub series: Vec<Series>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    pub series_id: Id,
    pub episode_id: Id,
    pub season: u32,
    pub episode: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Season {
    /// Stable: members without files keep their number but are not listed.
    pub number: u32,
    pub series_id: Id,
    pub episodes: Vec<Placement>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Show {
    pub group_id: Id,
    pub primary_series_id: Id,
    pub seasons: Vec<Season>,
    /// Each physical file appears once, at its earliest placement.
    pub files: Vec<(Id, Placement)>,
}

#[derive(Debug, Default)]
pub struct Mapping {
    pub shows: Vec<Show>,
    pub warnings: Vec<String>,
}

/// Groups that are nested or hold one series are left to per-series handling.
pub fn map_groups(groups: &[Group]) -> Mapping {
    let mut ordered: Vec<&Group> = groups.iter().collect();
    ordered.sort_by_key(|g| g.id);

    let mut result = Mapping::default();
    let mut claimed = HashSet::new();
    for group in ordered {
        let members = members_in_order(group);
        if group.id == 0 || group.id != group.top_level_id || members.len() < 2 {
            continue;
        }
        if members.iter().any(|s| claimed.contains(&s.id)) {
            result.warnings.push(format!(
                "Shoko group {} shares a series with an earlier group and was skipped",
                group.id
            ));
            continue;
        }
        claimed.extend(members.iter().map(|s| s.id));
        result.shows.push(map_show(group, &members));
    }
    result
}

/// A series on its own, as a single season: each file with its place.
pub fn map_series(series: &Series) -> Vec<(Id, Placement)> {
    let mut placed = HashSet::new();
    number_episodes(series, 1)
        .into_iter()
        .flat_map(|(placement, episode)| episode.files.iter().map(move |f| (*f, placement.clone())))
        .filter(|(file, _)| placed.insert(*file))
        .collect()
}

/// Air date, then series ID: the order of Shoko's `AllSeries`.
fn members_in_order(group: &Group) -> Vec<&Series> {
    let mut seen = HashSet::new();
    let mut members: Vec<&Series> = group
        .series
        .iter()
        .filter(|s| s.id > 0 && seen.insert(s.id))
        .collect();
    members.sort_by(|a, b| {
        let key = |s: &Series| (s.air_date.is_none(), s.air_date.clone(), s.id);
        key(a).cmp(&key(b))
    });
    members
}

fn map_show(group: &Group, members: &[&Series]) -> Show {
    let primary = group
        .main_series_id
        .filter(|id| members.iter().any(|s| s.id == *id))
        .unwrap_or(members[0].id);

    let mut seasons = Vec::new();
    let mut files: Vec<(Id, Placement)> = Vec::new();
    let mut placed_files: HashMap<Id, usize> = HashMap::new();
    for (index, series) in members.iter().enumerate() {
        let number = index as u32 + 1;
        let placements = number_episodes(series, number);
        if placements.is_empty() {
            continue;
        }
        // Seasons ascend and episodes are sorted, so the first placement of a file wins.
        for (placement, episode) in &placements {
            for file in &episode.files {
                placed_files.entry(*file).or_insert_with(|| {
                    files.push((*file, placement.clone()));
                    files.len() - 1
                });
            }
        }
        seasons.push(Season {
            number,
            series_id: series.id,
            episodes: placements.into_iter().map(|(p, _)| p).collect(),
        });
    }
    Show {
        group_id: group.id,
        primary_series_id: primary,
        seasons,
        files,
    }
}

/// Regular episodes keep their numbers (flattened if the series spans several
/// source seasons); every other type follows them.
fn number_episodes(series: &Series, season: u32) -> Vec<(Placement, &Episode)> {
    let (mut regular, mut other): (Vec<&Episode>, Vec<&Episode>) = series
        .episodes
        .iter()
        .filter(|e| !e.hidden && !e.files.is_empty())
        .partition(|e| e.kind == EpisodeKind::Regular);
    regular.sort_by_key(|e| (e.season.unwrap_or(1), e.number, e.id));
    other.sort_by_key(|e| (e.kind, e.number, e.id));

    let flatten = regular
        .iter()
        .map(|e| e.season.unwrap_or(1))
        .collect::<HashSet<_>>()
        .len()
        > 1;
    let mut used = HashSet::new();
    let mut out = Vec::new();
    for (index, episode) in regular.into_iter().enumerate() {
        let mut number = if flatten {
            index as u32 + 1
        } else {
            episode.number.max(1)
        };
        while !used.insert(number) {
            number += 1;
        }
        out.push((series.id, episode, number));
    }
    let first = used.iter().max().map_or(1, |n| n + 1);
    for (next, episode) in (first..).zip(other) {
        out.push((series.id, episode, next));
    }
    out.sort_by_key(|(_, _, number)| *number);
    out.into_iter()
        .map(|(series_id, e, number)| {
            (
                Placement {
                    series_id,
                    episode_id: e.id,
                    season,
                    episode: number,
                },
                e,
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ep(id: Id, kind: EpisodeKind, number: u32, files: &[Id]) -> Episode {
        Episode {
            id,
            kind,
            season: None,
            number,
            hidden: false,
            files: files.to_vec(),
        }
    }

    fn series(id: Id, date: &str, episodes: Vec<Episode>) -> Series {
        Series {
            id,
            air_date: Some(date.into()),
            episodes,
        }
    }

    fn group(series: Vec<Series>) -> Group {
        Group {
            id: 7,
            top_level_id: 7,
            main_series_id: Some(1),
            series,
        }
    }

    #[test]
    fn three_seasons_two_movies_and_an_ova_are_one_show() {
        let one = |id: Id, date: &str| {
            series(id, date, vec![ep(id * 10, EpisodeKind::Regular, 1, &[id])])
        };
        let mapping = map_groups(&[group(vec![
            one(4, "2019-07-01"),
            one(1, "2016-04-01"),
            one(6, "2022-01-01"),
            one(2, "2017-01-01"),
            one(3, "2018-04-01"),
            one(5, "2020-10-01"),
        ])]);
        assert_eq!(mapping.shows.len(), 1);
        let order: Vec<(u32, Id)> = mapping.shows[0]
            .seasons
            .iter()
            .map(|s| (s.number, s.series_id))
            .collect();
        assert_eq!(order, [(1, 1), (2, 2), (3, 3), (4, 4), (5, 5), (6, 6)]);
    }

    #[test]
    fn specials_follow_regulars_and_empty_members_keep_their_season() {
        let mapping = map_groups(&[group(vec![
            series(
                1,
                "2016",
                vec![
                    ep(13, EpisodeKind::Special, 1, &[3]),
                    ep(11, EpisodeKind::Regular, 1, &[1]),
                    ep(12, EpisodeKind::Regular, 2, &[2]),
                ],
            ),
            series(2, "2017", vec![ep(21, EpisodeKind::Regular, 1, &[])]),
            series(3, "2018", vec![ep(31, EpisodeKind::Regular, 1, &[4])]),
        ])]);
        let show = &mapping.shows[0];
        let first: Vec<(Id, u32)> = show.seasons[0]
            .episodes
            .iter()
            .map(|p| (p.episode_id, p.episode))
            .collect();
        assert_eq!(first, [(11, 1), (12, 2), (13, 3)]);
        assert_eq!(show.seasons[1].number, 3);
    }

    #[test]
    fn shared_file_belongs_to_the_earliest_season() {
        let mapping = map_groups(&[group(vec![
            series(1, "2016", vec![ep(11, EpisodeKind::Regular, 1, &[9])]),
            series(2, "2017", vec![ep(21, EpisodeKind::Regular, 1, &[9])]),
        ])]);
        assert_eq!(mapping.shows[0].files.len(), 1);
        assert_eq!(mapping.shows[0].files[0].1.season, 1);
    }

    #[test]
    fn single_series_and_nested_groups_are_not_mapped() {
        let lone = group(vec![series(1, "2016", vec![])]);
        let mut nested = group(vec![series(2, "2016", vec![]), series(3, "2016", vec![])]);
        nested.top_level_id = 99;
        assert!(map_groups(&[lone, nested]).shows.is_empty());
    }
}
