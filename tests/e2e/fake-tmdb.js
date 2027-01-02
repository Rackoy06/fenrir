// Stands in for TMDB and Shoko so the test needs no keys and no internet:
//   node fake-tmdb.js <anime folder made by media.js>
const http = require("http");
const fs = require("fs"), path = require("path");
const anime = process.argv[2];

// A 1x1 grey PNG.
const png = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNsaGioBwAFhAKAp+0kJgAAAABJRU5ErkJggg==",
  "base64",
);
const show = {
  id: 7,
  name: "Aurora Test",
  first_air_date: "2020-01-05",
  overview: "A made-up show for testing.",
  poster_path: "/aurora.png",
  vote_average: 7.8,
  aggregate_credits: { cast: [{ id: 500, name: "Ann Example", profile_path: "/ann.png", roles: [{ character: "Hero" }] }] },
};
const episodes = ["First", "Second", "Third"].map((name, i) => ({
  id: 70 + i,
  episode_number: i + 1,
  name,
  overview: `The ${name.toLowerCase()} episode.`,
}));

const film = (id, title) => ({
  id,
  title,
  release_date: `20${id}-01-01`,
  overview: `${title}.`,
  poster_path: "/moon.png",
  genres: [{ name: "Adventure" }],
  belongs_to_collection: { name: "Moon Collection", poster_path: "/moon.png" },
  recommendations: { results: [{ id: 43 - id }] },
});
const moons = { "Moon One": { ...film(21, "Moon One"), imdb_id: "tt0000021" }, "Moon Two": film(22, "Moon Two") };

// Shoko, under /shoko: one group of two series.
const series = (id, name, date) => ({
  IDs: { ID: id, TopLevelGroup: 5 },
  Name: name,
  Description: `About ${name}.`,
  AniDB: { AirDate: date },
  Images: { Posters: [] },
});
const first = series(1, "Comet", "2016-04-01");
const second = series(2, "Comet II", "2018-04-01");
const episode = (id, name) => ({
  List: [{ IDs: { ID: id }, Name: name, AniDB: { Type: "Episode", EpisodeNumber: 1 } }],
});
const files = () => ({
  Total: 2,
  List: ["Comet A/Comet 01.webm", "Comet B/Comet II 01.webm"].map((name, i) => ({
    ID: i + 1,
    Size: fs.statSync(path.join(anime, name)).size,
    Locations: [{ RelativePath: name }],
    SeriesIDs: [{ SeriesID: { ID: i + 1 }, EpisodeIDs: [{ ID: 11 + i }] }],
  })),
});
const shoko = {
  "/api/auth": () => ({ apikey: "test" }),
  "/api/v3/File": files,
  "/api/v3/Series/1": () => first,
  "/api/v3/Series/2": () => second,
  "/api/v3/Series/1/Episode": () => episode(11, "Launch"),
  "/api/v3/Series/2/Episode": () => episode(12, "Orbit"),
  "/api/v3/Series/1/Cast": () => [],
  "/api/v3/Series/2/Cast": () => [],
  "/api/v3/Group/5": () => ({ IDs: { ID: 5, MainSeries: 1 }, Name: "Comet Saga" }),
  "/api/v3/Group/5/Series": () => [first, second],
};

http
  .createServer((request, response) => {
    const url = new URL(request.url, "http://fake");
    if (url.pathname.startsWith("/t/p/")) {
      response.writeHead(200, { "content-type": "image/png" }).end(png);
      return;
    }
    // The filler list site, listing nothing.
    if (url.pathname.startsWith("/afl/")) {
      response.writeHead(200, { "content-type": "text/html" }).end("");
      return;
    }
    // IMDb's files and OMDb.
    if (url.pathname.startsWith("/imdb/")) {
      const rows = url.pathname.endsWith("ratings.tsv.gz") ? "tconst\taverageRating\tnumVotes\ntt0000021\t8.1\t9\n" : "";
      response.writeHead(200).end(require("zlib").gzipSync(rows));
      return;
    }
    if (url.pathname.startsWith("/omdb")) {
      response.writeHead(200, { "content-type": "application/json" });
      response.end(JSON.stringify({ Ratings: [{ Source: "Rotten Tomatoes", Value: "91%" }] }));
      return;
    }
    // TheTVDB, which here knows nothing beyond how to be signed in to.
    if (url.pathname.startsWith("/tvdb/")) {
      response.writeHead(200, { "content-type": "application/json" });
      response.end(JSON.stringify(url.pathname === "/tvdb/login" ? { data: { token: "test" } } : { data: [] }));
      return;
    }
    // A second Plex, where the same film was left part-way since.
    if (url.pathname.startsWith("/plex2/")) {
      response.setHeader("content-type", "application/json");
      const part = { title: "Colour Bars", viewOffset: 2000, duration: 10000, lastViewedAt: 4000000000, Media: [{ Part: [{ file: "/films/Colour Bars.webm", size: 1 }] }] };
      const replies = {
        "/plex2/library/sections": { MediaContainer: { Directory: [{ key: "1", type: "movie" }] } },
        "/plex2/library/sections/1/all": { MediaContainer: { Metadata: [part] } },
      };
      response.end(JSON.stringify(replies[url.pathname] ?? {}));
      return;
    }
    // Plex, with one film seen, for bringing history over.
    if (url.pathname.startsWith("/plex/")) {
      response.setHeader("content-type", "application/json");
      const seen = { title: "Colour Bars", viewCount: 1, Media: [{ Part: [{ file: "/films/Colour Bars.webm", size: 1 }] }] };
      const replies = {
        "/plex/library/sections": { MediaContainer: { Directory: [{ key: "1", type: "movie" }] } },
        "/plex/library/sections/1/all": { MediaContainer: { Metadata: [seen] } },
      };
      response.end(JSON.stringify(replies[url.pathname] ?? {}));
      return;
    }
    if (url.pathname.startsWith("/shoko/")) {
      const reply = shoko[url.pathname.slice("/shoko".length)];
      response.writeHead(reply ? 200 : 404, { "content-type": "application/json" });
      response.end(JSON.stringify(reply ? reply() : {}));
      return;
    }
    if (url.pathname === "/3/search/movie") {
      const found = moons[url.searchParams.get("query")];
      response.writeHead(200, { "content-type": "application/json" });
      response.end(JSON.stringify({ results: found ? [found] : [] }));
      return;
    }
    const replies = {
      "/3/movie/21": moons["Moon One"],
      "/3/movie/22": moons["Moon Two"],
      "/3/configuration": {},
      "/3/person/500": {
        name: "Ann Example",
        biography: "Ann was made up for testing.",
        birthday: "1980-05-01",
        place_of_birth: "Testville",
        combined_credits: {
          cast: [
            { media_type: "tv", id: 7, name: "Aurora Test", character: "Hero", vote_count: 9 },
            { media_type: "movie", id: 99, title: "Somewhere Else", character: "Pilot", release_date: "2019-02-02", poster_path: "/elsewhere.png", vote_count: 5 },
          ],
        },
      },
      "/3/movie/21/images": { posters: [{ file_path: "/moonalt.png" }] },
      "/3/search/tv": { results: url.searchParams.get("query") === "Aurora Test" ? [show] : [] },
      "/3/tv/7": show,
      "/3/tv/7/season/1": { episodes },
    };
    response.writeHead(200, { "content-type": "application/json" });
    response.end(JSON.stringify(replies[url.pathname] ?? { results: [] }));
  })
  .listen(8948, "0.0.0.0");
