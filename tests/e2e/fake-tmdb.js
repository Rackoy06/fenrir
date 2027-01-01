// Stands in for TMDB so the test needs no key and no internet: node fake-tmdb.js
const http = require("http");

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
  aggregate_credits: { cast: [{ name: "Ann Example", profile_path: "/ann.png", roles: [{ character: "Hero" }] }] },
};
const episodes = ["First", "Second", "Third"].map((name, i) => ({
  id: 70 + i,
  episode_number: i + 1,
  name,
  overview: `The ${name.toLowerCase()} episode.`,
}));

http
  .createServer((request, response) => {
    const url = new URL(request.url, "http://fake");
    if (url.pathname.startsWith("/t/p/")) {
      response.writeHead(200, { "content-type": "image/png" }).end(png);
      return;
    }
    const replies = {
      "/3/configuration": {},
      "/3/search/tv": { results: url.searchParams.get("query") === "Aurora Test" ? [show] : [] },
      "/3/tv/7": show,
      "/3/tv/7/season/1": { episodes },
    };
    response.writeHead(200, { "content-type": "application/json" });
    response.end(JSON.stringify(replies[url.pathname] ?? { results: [] }));
  })
  .listen(8948, "0.0.0.0");
