# Fenrir

Self-hosted media server and player. Early development: **not ready for real use**.

- **Fenrir Media Server**: Docker image with the browser player (`crates/server`).
- **Fenrir**: client-only app (`crates/ui`).

Start with [the specification](docs/FENRIR_SPECIFICATION.md), [features](docs/FEATURES.md),
[known issues](docs/KNOWN_ISSUES.md) and [deployment](docs/DEPLOYMENT.md).

## Licence
Free and open source.

| Part | Licence |
|---|---|
| `crates/server`, `crates/anime` | [GPL-3.0-or-later](LICENSE) |
| `crates/domain`, `crates/client`, `crates/ui` | [MPL-2.0](LICENSE-MPL-2.0) |
| Everything else in this repository | GPL-3.0-or-later |

## Credits

- Information courtesy of IMDb (https://www.imdb.com). Used with permission.
- Rotten Tomatoes scores, when a key is added, come from
  [OMDb](https://www.omdbapi.com).
- This product uses the TMDB API but is not endorsed or certified by
  [TMDB](https://www.themoviedb.org/).
- Metadata provided by [TheTVDB](https://thetvdb.com). Please consider adding
  missing information or [subscribing](https://thetvdb.com/subscribe).
- Anime filler lists from [Anime Filler List](https://www.animefillerlist.com/).
