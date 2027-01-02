// Drives clients against an already running server.
//   BASE        server address
//   PHASE       "first" (fresh server) or "restarted" (same config, after a restart)
//   MEDIA       media folder as the server sees it (first phase)
//   CONVERT     optional folder, as the server sees it, made by convert-media.sh
//   DESKTOP_EXE optional desktop client to test (Windows)
//   FILMS       films folder as the server sees it (media.js makes it beside MEDIA)
//   ANIME       anime folder as the server sees it (media.js makes it beside MEDIA)
//   SHOKO       stand-in Shoko's address as the server sees it
//   EXPECT_BUILT_IN_KEY set when the image was built with a TMDB key
// The first phase expects the server to be pointed at fake-tmdb.js.
const { chromium, devices } = require("playwright-core");
const { spawn } = require("child_process");
const fs = require("fs"), path = require("path");

const { BASE = "http://127.0.0.1:8940", PHASE = "first", MEDIA, CONVERT, DESKTOP_EXE, ANIME, SHOKO, FILMS, EXPECT_BUILT_IN_KEY } = process.env;
const shots = path.join(__dirname, "screenshots");
const credentials = { username: "admin", password: "synthetic-test-pw" };
const ok = (name, condition) => {
  console.log((condition ? "PASS " : "FAIL ") + name);
  if (!condition) process.exitCode = 1;
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const watchErrors = (page) => {
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  // The desktop WebView asks its own internal origin for a favicon; ignore only that.
  page.on("console", (m) => m.type() === "error" && !m.location().url.startsWith("http://dioxus.index.html/favicon") && errors.push(`${m.text()} ${m.location().url}`));
  return errors;
};

async function signIn(page) {
  await page.getByLabel("Username").fill(credentials.username);
  await page.getByLabel("Password").fill(credentials.password);
  await page.getByRole("button", { name: /Create account|Sign in/ }).click();
}

const tilesReady = (page) => page.locator(".tile").nth(2).waitFor();
const openShow = async (page) => {
  await page.locator(".tile", { hasText: "Aurora Test" }).locator("strong").click();
  await page.locator(".tile", { hasText: "Episode 3" }).waitFor();
  // The show's own Play button takes the focus as the page arrives.
  await page.getByRole("button", { name: /^(Play|Resume) S1 E/ }).waitFor();
};
const goTo = (page, name) => page.getByRole("navigation").getByRole("button", { name }).click();

async function browseAndPlay(page, label) {
  await tilesReady(page);
  ok(`${label}: a show is one tile`, (await page.locator(".tile").count()) === 3);
  await page.screenshot({ path: `${shots}/${label}-library.png` });
  await openShow(page);
  ok(`${label}: the show opens to its episodes`, (await page.locator(".tile").count()) === 3);

  const focused = () => page.evaluate(() => [...document.querySelectorAll(".tile")].indexOf(document.activeElement));
  await page.locator(".tile").first().focus();
  await page.keyboard.press("ArrowRight");
  await sleep(300);
  ok(`${label}: right arrow moves focus`, (await focused()) === 1);
  // Enter opens the episode's page, where Play already has focus.
  await page.keyboard.press("Enter");
  const play = page.getByRole("button", { name: /^(Play|Resume)$/ });
  await play.waitFor();
  await page.waitForFunction(() => document.activeElement?.classList.contains("play"));
  await page.screenshot({ path: `${shots}/${label}-details.png` });
  await page.keyboard.press("Enter");
  await page.waitForFunction(() => document.getElementById("player")?.currentTime > 1, null, { timeout: 20000 });
  ok(`${label}: video plays from the server`, true);
  await page.screenshot({ path: `${shots}/${label}-player.png` });
  await page.evaluate(() => document.getElementById("player").pause());
  await sleep(500);
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Resume" }).waitFor();
  await page.waitForFunction(() => document.activeElement?.classList.contains("play"));
  ok(`${label}: its page offers to resume`, true);
  await page.keyboard.press("Escape");
  await tilesReady(page);
  await sleep(500);
  ok(`${label}: focus returns to the same tile`, (await focused()) === 1);
  ok(`${label}: progress shown`, (await page.locator(".tile").nth(1).locator(".started").count()) === 1);
}

// The request a signed-in page would make.
async function call(page, method, url, data) {
  const session = await page.evaluate(() => JSON.parse(localStorage.getItem("fenrir.session")));
  const headers = { authorization: `Bearer ${session.token}` };
  return page.request.fetch(`${BASE}/api${url}`, { method, headers, data });
}

// Posters, badges, the show's description and cast, and editing an episode.
async function metadata(page) {
  const show = page.locator(".tile", { hasText: "Aurora Test" });
  await show.locator("img").waitFor();
  await page.waitForFunction(() => document.querySelector(".tile img")?.naturalWidth > 0);
  ok("details: posters load through the server", true);
  ok("details: a show counts what is left to watch", (await show.locator(".badge").textContent()) === "3");
  await openShow(page);
  await page.getByText("A made-up show for testing.").waitFor();
  await page.locator(".score", { hasText: "TMDB" }).getByText("7.8").waitFor();
  await page.getByText("Ann Example").waitFor();
  ok("details: the show has a description, rating and cast", true);
  ok("details: the cast row has arrows", (await page.getByRole("button", { name: "Scroll Cast on" }).count()) === 1);
  await page.screenshot({ path: `${shots}/web-show.png` });

  await page.getByRole("button", { name: /Ann Example/ }).click();
  await page.getByText("Ann was made up for testing.").waitFor();
  await page.getByText("Born 1 May 1980").waitFor();
  await page.getByRole("heading", { name: "In your library" }).waitFor();
  await page.getByRole("heading", { name: "Other films and shows" }).waitFor();
  await page.getByText("Somewhere Else").waitFor();
  ok("people: a cast member has a page with their other work", true);
  await page.screenshot({ path: `${shots}/web-person.png`, fullPage: true });
  await page.locator(".cell", { hasText: "Aurora Test" }).getByRole("button").click();
  await page.getByText("A made-up show for testing.").waitFor();
  await page.getByRole("button", { name: "Back", exact: true }).click();
  await page.getByText("Ann was made up for testing.").waitFor();
  await page.getByRole("button", { name: "Back", exact: true }).click();
  await page.getByText("A made-up show for testing.").waitFor();
  ok("people: Back returns through the person to the show", true);

  await page.locator(".tile", { hasText: "Episode 3" }).locator("strong").click();
  await page.getByText("The third episode.").waitFor();
  await page.getByRole("heading", { name: "More from this season" }).waitFor();
  await page.locator(".file-facts").getByText("Video").waitFor();
  ok("details: an episode's page has its file's facts and the rest of the season", true);
  await page.screenshot({ path: `${shots}/web-episode.png` });
  await page.getByRole("button", { name: "Mark watched" }).click();
  await page.getByRole("button", { name: "Mark unwatched" }).waitFor();
  await page.getByRole("button", { name: "More options" }).click();
  await page.getByRole("menuitem", { name: "Edit details" }).click();
  await page.getByLabel("Title").fill("Finale");
  await page.getByRole("button", { name: "Save" }).click();
  await page.getByRole("heading", { name: "Finale" }).waitFor();
  ok("details: an episode can be renamed", true);
  await page.getByRole("button", { name: "Back", exact: true }).click();
  await page.locator(".tile", { hasText: "Finale" }).locator(".tick").waitFor();
  ok("details: a watched episode has a tick", true);
  await page.getByRole("button", { name: "Back", exact: true }).click();
  await tilesReady(page);

  // Pointing at a poster offers Play in its middle, and a menu that leads to editing.
  const first = page.locator(".cell", { hasText: "Colour Bars" });
  const opacity = (locator) => locator.evaluate((e) => getComputedStyle(e).opacity);
  ok("posters: nothing over them until pointed at", (await opacity(first.locator(".quick"))) === "0");
  await first.hover();
  const [tile, quick] = [await first.locator(".poster").boundingBox(), await first.locator(".quick").boundingBox()];
  const centred = Math.abs(tile.x + tile.width / 2 - (quick.x + quick.width / 2)) < 2 && Math.abs(tile.y + tile.height / 2 - (quick.y + quick.height / 2)) < 2;
  ok("posters: Play appears in the middle", (await opacity(first.locator(".quick"))) === "1" && centred);
  await first.getByRole("button", { name: /^Options for/ }).click();
  await page.screenshot({ path: `${shots}/web-menu.png` });
  await page.getByRole("menuitem", { name: "Edit details" }).click();
  await page.getByLabel("Title").waitFor();
  ok("posters: the menu goes straight to editing", true);
  await page.getByRole("button", { name: "Back", exact: true }).click();
  await tilesReady(page);

  await page.getByRole("button", { name: "Library options" }).click();
  await page.getByRole("menuitem", { name: "Update all details" }).click();
  await page.getByText("Working…").waitFor({ state: "detached", timeout: 30000 });
  await show.locator("img").waitFor();
  ok("details: a whole library can be updated at once", (await page.locator(".error").count()) === 0);

  const search = page.getByRole("searchbox", { name: "Search" });
  await search.fill("boreal");
  await page.getByRole("heading", { name: "Search results" }).waitFor();
  await page.locator(".tile", { hasText: "Borealis Test" }).waitFor();
  await page.waitForFunction(() => document.querySelectorAll(".tile").length === 1);
  ok("search: finds a show by part of its name", (await search.evaluate((e) => e === document.activeElement)));
  await search.fill("nothing is called this");
  await page.getByText("Nothing by that name.").waitFor();
  await search.fill("");
  await tilesReady(page);
  ok("search: clearing it goes back", (await page.locator(".tile").count()) === 3);
}

// A film library: collections and recommendations.
async function films(page) {
  const all = await (await call(page, "GET", "/libraries")).json();
  const id = all.find((l) => l.kind === "movies").id;
  await call(page, "POST", `/libraries/${id}/folders`, { path: FILMS });
  await call(page, "POST", `/libraries/${id}/scan`);
  await page.reload();
  await page.getByRole("heading", { name: "Recently added in Movies" }).waitFor();
  await page.screenshot({ path: `${shots}/web-home.png` });
  ok("home: a strip for each library", (await page.locator(".shelf-head h3").allTextContents()).includes("Recently added in Movies"));
  await goTo(page, "Movies");
  await page.getByRole("button", { name: "Collections" }).click();
  await page.locator(".card", { hasText: "Moon Collection" }).click();
  await page.locator(".tile", { hasText: "Moon Two" }).waitFor();
  ok("films: a collection lists its films", (await page.locator(".tile").count()) === 2);
  await page.locator(".tile", { hasText: "Moon One" }).locator("strong").click();
  await page.getByRole("heading", { name: "Recommended" }).waitFor();
  ok("films: a film's page recommends another", (await page.locator(".card", { hasText: "Moon Two" }).count()) === 1);
  await page.screenshot({ path: `${shots}/web-film.png` });
  // Ratings say whose they are.
  const score = (name) => page.locator(".score", { hasText: name });
  await call(page, "PUT", "/metadata/omdb", { key: "test" });
  await page.waitForTimeout(2000);
  await goTo(page, "Movies");
  await page.locator(".tile", { hasText: "Moon One" }).locator("strong").click();
  await score("IMDb").getByText("8.1").waitFor();
  await score("Rotten Tomatoes").getByText("91%").waitFor();
  ok("ratings: IMDb and Rotten Tomatoes are named", true);
  await page.screenshot({ path: `${shots}/web-ratings.png` });
  await page.getByRole("button", { name: "Settings" }).click();
  await page.getByRole("group", { name: "Ratings shown" }).getByRole("button", { name: "IMDb" }).click();
  await page.waitForTimeout(500);
  await goTo(page, "Movies");
  await page.locator(".tile", { hasText: "Moon One" }).locator("strong").click();
  await score("Rotten Tomatoes").waitFor();
  ok("ratings: one can be hidden", (await score("IMDb").count()) === 0);
  await page.getByRole("button", { name: "Settings" }).click();
  await page.getByRole("group", { name: "Ratings shown" }).getByRole("button", { name: "IMDb" }).click();
  await page.waitForTimeout(500);
  await goTo(page, "Movies");
  await page.locator(".tile", { hasText: "Moon One" }).locator("strong").click();
  // Another poster from the list, then one of our own.
  const art = () => page.locator(".info .art").getAttribute("src");
  const change = async () => {
    await page.getByRole("button", { name: "More options" }).click();
    await page.getByRole("menuitem", { name: "Change poster" }).click();
  };
  await change();
  await page.getByRole("button", { name: "Use poster 1" }).click();
  await page.waitForFunction(() => document.querySelector(".info .art")?.src.includes("moonalt"));
  ok("posters: another can be picked", true);
  await change();
  const picture = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNsaGioBwAFhAKAp+0kJgAAAABJRU5ErkJggg==", "base64");
  await page.locator(".posters input[type=file]").setInputFiles({ name: "mine.png", mimeType: "image/png", buffer: picture });
  await page.waitForFunction(() => document.querySelector(".info .art")?.src.includes("/own"));
  await page.waitForFunction(() => document.querySelector(".info .art")?.naturalWidth > 0);
  ok("posters: one's own can be uploaded", (await art()).includes("/own"));
  await change();
  await page.getByRole("button", { name: "Automatic" }).click();
  await page.waitForFunction(() => document.querySelector(".info .art")?.src.endsWith("/moon.png"));
  ok("posters: and Automatic puts the usual one back", true);
  const folder = (await (await call(page, "GET", "/libraries")).json()).find((l) => l.id === id).folders[0].id;
  await call(page, "DELETE", `/libraries/${id}/folders/${folder}`);
  await page.reload();
  await tilesReady(page);
}

// Links the Anime library to Shoko in Settings, then unlinks it.
async function shoko(page) {
  const all = await (await call(page, "GET", "/libraries")).json();
  const id = all.find((l) => l.kind === "anime").id;
  await call(page, "POST", `/libraries/${id}/folders`, { path: ANIME });
  await call(page, "POST", `/libraries/${id}/scan`);
  await page.reload();
  const nav = page.getByRole("navigation");
  await nav.getByRole("button", { name: "Settings" }).click();
  await page.getByRole("button", { name: "Edit Anime" }).click();
  await page.getByText("Shoko (optional, for anime)").click();
  await page.getByLabel("Shoko address").fill(SHOKO);
  await page.getByRole("button", { name: "Link", exact: true }).click();
  await page.getByText("2 of 2 files recognised.").waitFor({ timeout: 20000 });
  ok("shoko: linking from Settings recognises the files", true);
  await page.screenshot({ path: `${shots}/web-shoko-settings.png` });
  await nav.getByRole("button", { name: "Anime" }).click();
  await page.locator(".tile", { hasText: "Comet Saga" }).locator("strong").click();
  await page.locator(".tile", { hasText: "Orbit" }).waitFor();
  const seasons = await page.locator(".shelf-head h3").allTextContents();
  ok("shoko: a group is one show with a season per series", seasons.join() === "Comet,Comet II");
  await page.screenshot({ path: `${shots}/web-shoko-show.png` });
  await page.getByRole("group", { name: "Jump to season" }).getByRole("button", { name: "Comet II" }).click();
  await page.waitForFunction(() => document.activeElement?.matches(".tile") && document.activeElement.textContent.includes("Orbit"));
  ok("series: a season can be jumped to", true);
  // An episode's page leads back to its season, and to its show.
  const orbit = page.locator(".tile", { hasText: "Orbit" });
  const link = (name) => page.locator(".meta").getByRole("button", { name, exact: true }).click();
  await orbit.locator("strong").click();
  await link("Season 2");
  await page.waitForFunction(() => document.activeElement?.matches(".tile") && document.activeElement.textContent.includes("Orbit"));
  ok("series: an episode's season opens the show there", (await page.locator(".tile", { hasText: "Launch" }).count()) === 1);
  // Back retraces it: the episode, the show it was opened from, the library.
  const back = () => page.getByRole("button", { name: "Back", exact: true }).click();
  await back();
  await page.getByRole("heading", { name: "Orbit", exact: true }).waitFor();
  await back();
  await page.waitForFunction(() => document.activeElement?.matches(".tile") && document.activeElement.textContent.includes("Orbit"));
  await back();
  await page.locator(".tile", { hasText: "Comet Saga" }).waitFor();
  ok("series: Back from there returns to the episode", (await page.getByRole("button", { name: "Back", exact: true }).count()) === 0);
  // The compact view: a poster per season, opening to its episodes.
  await nav.getByRole("button", { name: "Settings" }).click();
  await page.getByRole("button", { name: "Compact" }).click();
  await nav.getByRole("button", { name: "Anime" }).click();
  await page.locator(".tile", { hasText: "Comet Saga" }).locator("strong").click();
  await page.locator(".seasons .cell").nth(1).waitFor();
  ok("series: compact shows a card for each season", (await page.locator(".seasons .cell").count()) === 2 && (await page.locator(".tile", { hasText: "Orbit" }).count()) === 0);
  await page.screenshot({ path: `${shots}/web-seasons-compact.png` });
  await page.locator(".seasons button", { hasText: "Comet II" }).click();
  await page.locator(".tile", { hasText: "Orbit" }).waitFor();
  ok("series: a season opens to its episodes", (await page.locator(".tile", { hasText: "Launch" }).count()) === 0);
  await page.screenshot({ path: `${shots}/web-season-open.png` });
  await orbit.locator("strong").click();
  await link("Comet Saga");
  await page.locator(".seasons button", { hasText: "Comet II" }).click();
  await orbit.locator("strong").click();
  await link("Season 2");
  await orbit.waitFor();
  ok("series: and in the compact view, both open the right page", (await page.locator(".tile", { hasText: "Launch" }).count()) === 0);
  await back();
  await page.getByRole("heading", { name: "Orbit", exact: true }).waitFor();
  await back();
  await orbit.waitFor();
  ok("series: and Back returns to the episode, then its season", (await page.locator(".tile", { hasText: "Launch" }).count()) === 0);
  await page.getByRole("button", { name: "All seasons" }).click();
  await page.locator(".seasons .cell").nth(1).waitFor();
  // Several marked at once, and back again.
  const select = async (watched) => {
    await page.getByRole("button", { name: "Select", exact: true }).click();
    await page.getByRole("button", { name: "Select all" }).click();
    if (watched) await page.screenshot({ path: `${shots}/web-select.png` });
    await page.getByRole("button", { name: watched ? "Mark watched" : "Mark unwatched" }).click();
    await page.getByRole("toolbar", { name: "Selected" }).waitFor({ state: "detached" });
  };
  await select(true);
  await page.waitForFunction(() => document.querySelectorAll(".seasons .badge.tick").length === 2);
  const tickBox = await page.locator(".seasons .badge.tick").first().boundingBox();
  ok("details: the watched tick sits in a true circle", Math.abs(tickBox.width - tickBox.height) < 0.5);
  ok("select: every season can be marked watched at once", true);
  await select(false);
  await page.waitForFunction(() => document.querySelectorAll(".seasons .badge.tick").length === 0);
  ok("select: and marked unwatched again", true);
  await nav.getByRole("button", { name: "Settings" }).click();
  await page.getByRole("button", { name: "Expanded" }).click();
  ok("series: the view can be chosen in Settings", true);
  await call(page, "DELETE", `/libraries/${id}/shoko`);
  const folder = (await (await call(page, "GET", "/libraries")).json()).find((l) => l.id === id).folders[0].id;
  await call(page, "DELETE", `/libraries/${id}/folders/${folder}`);
  await page.reload();
  await tilesReady(page);
}

// Plays a film with AC3 sound, then removes its library again.
async function conversion(page) {
  const api = (method, url, data) => call(page, method, url, data);
  const library = await (await api("POST", "/libraries", { name: "Convert", path: CONVERT })).json();
  await api("POST", `/libraries/${library.id}/scan`);
  await page.reload();
  await page.getByRole("navigation").getByRole("button", { name: "Convert" }).click();
  await page.getByRole("button", { name: /^Play .*Surround Film/ }).click();
  await page.waitForFunction(() => document.getElementById("player")?.currentTime > 2, null, { timeout: 30000 });
  const heard = await page.evaluate(() => document.getElementById("player").webkitAudioDecodedByteCount);
  ok("convert: AC3 film plays with sound", heard > 0);
  const cues = () => page.evaluate(() => [...document.getElementById("player").textTracks].flatMap((t) => [...(t.cues || [])].map((c) => c.text)).join());
  // The audio and subtitle lists open from one button.
  const tracks = async () => {
    await page.mouse.move(300, 300);
    await page.mouse.move(320, 320);
    await page.getByRole("button", { name: "Audio and subtitles" }).click();
  };
  const group = (name) => page.getByRole("group", { name });
  const chosen = (name) => group(name).locator('[aria-checked="true"]').textContent();
  await tracks();
  ok("tracks: subtitles start off", (await chosen("Subtitles")) === "Off" && (await cues()) === "");
  await group("Subtitles").getByRole("menuitemradio", { name: "English" }).click();
  await page.waitForFunction(() => document.getElementById("player").textTracks[0]?.cues?.length > 0, null, { timeout: 30000 });
  ok("tracks: subtitles can be turned on", (await cues()) === "Hello there");
  // Styled subtitles are drawn on a canvas over the video, with the film's font.
  await page.waitForFunction(() => [...document.querySelectorAll(".libassjs-canvas")].some((c) => c.width && c.getContext("2d").getImageData(0, 0, c.width, c.height).data.some((v, i) => i % 4 === 3 && v > 0)), null, { timeout: 30000 });
  ok("tracks: styled subtitles are drawn", await page.evaluate(() => document.getElementById("player").textTracks[0].mode === "hidden"));
  ok("tracks: the film's fonts are served", await page.evaluate(async () => {
    const font = performance.getEntriesByType("resource").length && (await (await fetch(document.querySelector("track").src.replace(/\/\d+\?.*$/, "/fonts/0"))).arrayBuffer());
    return font.byteLength > 1000;
  }));
  const restarted = page.waitForResponse((r) => r.url().endsWith("/play") && r.ok());
  await group("Audio").getByRole("menuitemradio", { name: "Japanese" }).click();
  await restarted;
  await page.waitForFunction(() => document.getElementById("player")?.currentTime > 8, null, { timeout: 30000 }).catch(async () => console.log("state", JSON.stringify(await page.evaluate(() => { const v = document.getElementById("player"); return [v.currentTime, v.duration, v.paused, v.ended, v.readyState]; }))));
  const playing = await page.evaluate(() => { const v = document.getElementById("player"); return v.currentTime > 8 && !v.paused; });
  ok("tracks: it carries on playing after the change", playing);
  ok("tracks: the sound can be changed while watching", (await chosen("Audio")) === "Japanese");
  await page.screenshot({ path: `${shots}/web-tracks.png` });
  // The first Escape shuts the list, the second leaves.
  await page.keyboard.press("Escape");
  await page.keyboard.press("Escape");
  // Subtitles that are slow to be read out of the file must not hold the video.
  let arrived = false;
  await page.route("**/api/subtitles/**", async (route) => {
    await sleep(12000);
    arrived = true;
    await route.continue().catch(() => {});
  });
  await page.getByRole("button", { name: /^Play .*Surround Film/ }).click();
  await page.waitForFunction(() => document.getElementById("player")?.currentTime > 1, null, { timeout: 10000 }).catch(() => {});
  ok("player: the film starts without waiting for subtitles", !arrived && (await page.evaluate(() => document.getElementById("player")?.currentTime > 1)));
  await page.waitForFunction(() => document.getElementById("player")?.textTracks[0]?.cues?.length > 0, null, { timeout: 30000 });
  await page.unroute("**/api/subtitles/**");
  await tracks();
  ok("tracks: a subtitle file beside the film is offered", (await group("Subtitles").getByRole("menuitemradio", { name: /French/ }).count()) === 1);
  ok("tracks: both choices are remembered", (await chosen("Audio")) === "Japanese" && (await chosen("Subtitles")) === "English");
  await page.screenshot({ path: `${shots}/web-player-menu.png` });
  await page.keyboard.press("Escape");
  // Anywhere on the timeline, converted that far or not.
  await page.waitForFunction(() => document.getElementById("player")?.currentTime > 2, null, { timeout: 30000 });
  const bar = page.getByRole("slider", { name: "Position" });
  const target = await bar.evaluate((e) => {
    e.value = String(Math.round(Number(e.max) * 0.7));
    const to = Number(e.value);
    e.dispatchEvent(new Event("input", { bubbles: true }));
    e.dispatchEvent(new Event("change", { bubbles: true }));
    return to;
  });
  await page.waitForFunction((to) => {
    const v = document.getElementById("player");
    const at = Number(document.querySelector('[aria-label="Position"]')?.value);
    return v && !v.paused && v.readyState > 2 && at >= to && at < to + 8;
  }, target, { timeout: 30000 });
  ok("player: anywhere on the timeline can be chosen", true);
  await page.mouse.move(340, 340);
  await page.screenshot({ path: `${shots}/web-player-controls.png` });
  await page.getByRole("button", { name: "Pause" }).click();
  await page.getByRole("button", { name: "Play", exact: true }).waitFor();
  ok("player: it pauses from its own controls", await page.evaluate(() => document.getElementById("player").paused));
  await page.keyboard.press("Escape");
  await page.locator(".tile", { hasText: "Old Disc Film" }).waitFor();
  await page.getByRole("button", { name: /^Play .*Old Disc Film/ }).click();
  await page.waitForFunction(() => document.getElementById("player")?.currentTime > 4 && document.getElementById("player").videoWidth > 0, null, { timeout: 60000 });
  ok("convert: a picture the browser cannot decode is converted", true);
  await page.keyboard.press("Escape");
  await page.locator(".tile", { hasText: "Surround Film" }).waitFor();

  // Skipping the opening, as the file's chapters mark it.
  const time = () => page.evaluate(() => document.getElementById("player")?.currentTime ?? 0);
  await page.getByRole("button", { name: /^Play .*Chapter Film/ }).click();
  await page.getByRole("button", { name: "Skip intro" }).click({ timeout: 20000 });
  await page.waitForFunction(() => document.getElementById("player")?.currentTime >= 15, null, { timeout: 10000 });
  ok("skip: a button jumps past the opening", (await time()) < 25);
  await page.keyboard.press("Escape");
  await page.locator(".tile", { hasText: "Chapter Film" }).waitFor();
  const film = (await (await api("GET", `/items?library_id=${library.id}`)).json()).items.find((i) => i.title.includes("Chapter Film"));
  await api("PUT", `/items/${film.id}/progress`, { position_ms: 0, watched: false, duration_ms: 0 });
  await api("PUT", "/preferences", { hide_filler: false, skip_intro: "automatic", skip_credits: "ask" });
  await page.reload();
  await page.getByRole("navigation").getByRole("button", { name: "Convert" }).click();
  await page.getByRole("button", { name: /^Play .*Chapter Film/ }).click();
  await page.waitForFunction(() => document.getElementById("player")?.currentTime >= 15, null, { timeout: 12000 });
  ok("skip: it can be left to skip by itself", true);
  await page.keyboard.press("Escape");
  await api("PUT", "/preferences", { hide_filler: false, skip_intro: "ask", skip_credits: "ask" });
  await page.locator(".tile", { hasText: "Chapter Film" }).locator("strong").click();
  await page.getByRole("button", { name: "More options" }).first().click();
  await page.getByRole("menuitem", { name: "Intro and credits" }).click();
  await page.getByLabel("Intro starts").waitFor();
  ok("skip: the times can be seen and corrected", (await page.getByLabel("Intro starts").inputValue()) === "0:05" && (await page.getByLabel("Intro ends").inputValue()) === "0:15");
  await page.screenshot({ path: `${shots}/web-markers.png` });
  await page.keyboard.press("Escape");
  await page.reload();

  await api("DELETE", `/libraries/${library.id}`);
  await page.reload();
  await tilesReady(page);
}

async function browser_(browser) {
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  const errors = watchErrors(page);
  await page.goto(BASE);
  if (PHASE === "restarted") {
    await signIn(page);
    await goTo(page, "TV");
    await tilesReady(page);
    ok("restart: account and library persisted", (await page.locator(".tile").count()) === 3);
    await openShow(page);
    ok("restart: watch progress persisted", (await page.locator(".tile .started").count()) === 1);
    ok("restart: edited title persisted", (await page.locator(".tile", { hasText: "Finale" }).count()) === 1);
    if (EXPECT_BUILT_IN_KEY) {
      const key = await (await call(page, "GET", "/metadata/key")).json();
      ok("restart: the image has a TMDB key built in", key.built_in === true);
    }
    return;
  }
  await page.getByLabel("Username").waitFor();
  await page.screenshot({ path: `${shots}/web-signin.png` });
  await signIn(page);
  const nav = page.getByRole("navigation").getByRole("button");
  await page.getByText("Tell Fenrir where").waitFor();
  ok("web: empty libraries are not in the sidebar", (await nav.allTextContents()).join() === "Settings");
  await nav.filter({ hasText: "Settings" }).click();
  const order = () => page.locator(".libraries > li strong:first-of-type").allTextContents();
  await page.locator(".libraries > li").nth(2).waitFor();
  ok("web: default libraries", (await order()).join() === "Movies,TV,Anime");
  const addToTv = page.getByRole("button", { name: "Add folder to TV" });
  await addToTv.click();
  await page.getByLabel("Folder path").fill("/no/such/folder");
  await page.getByRole("button", { name: "Use this folder" }).click();
  await page.getByText("Not saved: not a readable directory").waitFor();
  ok("web: a bad folder says why", true);
  // The browser logs that one refusal; it was asked for.
  await sleep(300);
  ok("web: only the expected refusal so far", errors.length === 1 && errors[0].includes("/folders"));
  errors.length = 0;
  // Go one level above and pick the folder from the list.
  await addToTv.click();
  await page.getByLabel("Folder path").fill(path.posix.dirname(MEDIA));
  await page.getByLabel("Folder path").press("Enter");
  await page.locator(".picker").getByRole("button", { name: path.posix.basename(MEDIA), exact: true }).click();
  await page.getByText("Aurora Test").first().waitFor();
  await page.screenshot({ path: `${shots}/web-picker.png` });
  await page.getByRole("button", { name: "Use this folder" }).click();
  await page.getByText("Added 5 files").waitFor();
  ok("web: a library with a folder joins the sidebar", (await nav.allTextContents()).join() === "TV,Settings");
  const first = (name) => page.waitForFunction((n) => document.querySelector(".libraries strong").textContent === n, name);
  await page.getByRole("button", { name: "Reorder TV" }).press("ArrowUp");
  await first("TV");
  ok("web: libraries can be reordered", true);
  const rows = page.locator(".libraries > li");
  // All three on screen first: a drag does not scroll the page for itself.
  await rows.nth(2).evaluate((e) => e.scrollIntoView({ block: "end" }));
  await rows.nth(2).locator(".handle").dragTo(rows.nth(0));
  await first("Anime");
  ok("web: libraries can be dragged into order", (await order()).join() === "Anime,TV,Movies");
  await page.getByLabel("Automatic scanning").selectOption("360");
  await page.getByText("Saved").waitFor();
  ok("web: scan schedule saves", true);
  const colour = () => page.evaluate(() => getComputedStyle(document.querySelector(".wordmark")).color);
  const before = await colour();
  await page.getByRole("button", { name: "Midnight" }).click();
  ok("colours: one press changes them, and the logo stays", (await colour()) !== before && (await page.locator(".sidebar .wordmark").isVisible()));
  await page.screenshot({ path: `${shots}/web-colours.png` });
  await page.getByRole("button", { name: "Silver" }).click();
  await page.screenshot({ path: `${shots}/web-settings.png` });
  // A family account, made here and used on another device.
  await page.getByRole("textbox", { name: "Their name" }).fill("sam");
  await page.getByLabel("Their password").fill("synthetic-sam-pw");
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await page.getByRole("group", { name: "sam" }).waitFor();
  ok("people: someone can be added from Settings", true);
  const theirs = await page.context().browser().newContext();
  const sam = await theirs.newPage();
  await sam.goto(BASE);
  await sam.getByLabel("Username").fill("sam");
  await sam.getByLabel("Password").fill("synthetic-sam-pw");
  await sam.getByRole("button", { name: /sign in/i }).click();
  await sam.getByRole("navigation").getByRole("button", { name: "Settings" }).click();
  await sam.getByText("This device").waitFor();
  ok("dashboard: only the administrator has it", (await sam.getByRole("button", { name: "Dashboard" }).count()) === 0);
  ok("people: they sign in, and see no server settings", (await sam.getByRole("heading", { name: "People" }).count()) === 0);
  await page.screenshot({ path: `${shots}/web-people.png`, fullPage: true });
  const group = page.getByRole("group", { name: "sam" });
  await group.getByRole("button", { name: "Remove" }).click();
  await group.getByRole("button", { name: "Press again to confirm" }).click();
  await group.waitFor({ state: "detached" });
  await sam.reload();
  await sam.getByRole("button", { name: /sign in/i }).waitFor();
  ok("people: removing an account signs it out", true);
  await theirs.close();
  await nav.filter({ hasText: "TV" }).click();
  await metadata(page);
  await browseAndPlay(page, "web");

  await page.getByRole("button", { name: "Dashboard" }).click();
  await page.getByRole("button", { name: "Back up now" }).click();
  await page.getByText("Backed up.").waitFor();
  const saved = page.waitForEvent("download");
  await page.getByRole("button", { name: "Download" }).first().click();
  ok("dashboard: a backup can be made and downloaded", /^fenrir-manual-\d+\.db$/.test((await saved).suggestedFilename()));
  await page.screenshot({ path: `${shots}/web-dashboard.png`, fullPage: true });
  await page.getByLabel("Address").fill(SHOKO.replace(/shoko$/, "plex"));
  await page.getByLabel("Plex token").fill("synthetic-plex-token");
  await page.getByRole("button", { name: "See what would change" }).click();
  await page.getByText("1 to mark watched and 0 places").waitFor();
  await page.getByRole("button", { name: "Bring them over" }).click();
  await page.getByText("Done: 1 marked watched").waitFor();
  ok("import: watch history is shown first, then brought over", true);
  await page.screenshot({ path: `${shots}/web-import.png`, fullPage: true });
  // Put it back: later checks count what is unwatched.
  const bars = (await (await call(page, "GET", "/items?search=Colour")).json()).items[0];
  await call(page, "PUT", `/items/${bars.id}/progress`, { position_ms: 0, watched: false });
  // Something left part-way arrives with its bar, not just the word "Resume".
  await call(page, "POST", "/import", { source: "plex", url: SHOKO.replace(/shoko$/, "plex2"), token: "t", user: "", into: (await (await call(page, "GET", "/users")).json()).find((u) => u.is_admin).id, apply: true });
  const part = (await (await call(page, "GET", "/items?search=Colour")).json()).items[0];
  ok("import: a part-way place comes with its length", part.position_ms === 2000 && part.duration_ms > 0);
  await call(page, "PUT", `/items/${bars.id}/progress`, { position_ms: 0, watched: false });
  await nav.filter({ hasText: "TV" }).click();
  await openShow(page);

  // A playlist of two episodes, made from the first one's page.
  const episodes = (await (await call(page, "GET", "/items?search=Aurora")).json()).items;
  // By keyboard: a click in the middle of a poster plays it.
  await page.locator(".tile").first().focus();
  await page.keyboard.press("Enter");
  await page.getByRole("button", { name: "Add to playlist" }).click();
  await page.getByLabel("New playlist").fill("Tonight");
  await page.getByRole("button", { name: "Create" }).click();
  await page.getByText("Added to the playlist.").waitFor();
  await call(page, "POST", `/playlists/${(await (await call(page, "GET", "/playlists")).json())[0].id}/items`, { items: [episodes[2].id], shows: [], watched: false });
  await nav.filter({ hasText: "Playlists" }).click();
  await page.getByRole("button", { name: "Play Tonight" }).waitFor();
  await page.screenshot({ path: `${shots}/web-playlists.png` });
  ok("playlists: made from a page and listed in order", (await page.locator(".playlist .setting").count()) === 3);
  // Played through: the next is the playlist's, not the show's second episode.
  await page.getByRole("button", { name: /^Play from / }).first().click();
  await page.waitForFunction(() => document.getElementById("player")?.currentTime > 0.5, null, { timeout: 20000 });
  const asked = page.waitForRequest((r) => r.url().endsWith(`/items/${episodes[2].id}/play`));
  await page.mouse.move(300, 300);
  await page.getByRole("button", { name: "Next episode" }).click();
  await asked;
  ok("playlists: playing through follows the list", true);
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Play Tonight" }).waitFor();
  // Put back what playing changed: the restart checks count what is part-watched.
  await call(page, "POST", "/watched", { items: [episodes[0].id, episodes[2].id], shows: [], watched: false });
  await page.getByRole("button", { name: "Delete playlist" }).click();
  await page.getByRole("button", { name: "Press again to confirm" }).click();
  await nav.filter({ hasText: "Playlists" }).waitFor({ state: "detached" });
  ok("playlists: deleting the last one takes it out of the sidebar", true);
  await nav.filter({ hasText: "TV" }).click();
  await openShow(page);

  await page.getByRole("button", { name: "Back", exact: true }).click();
  await page.locator(".tile", { hasText: "Colour Bars" }).waitFor();
  const titles = () => page.locator(".tile strong").allTextContents();
  await page.getByLabel("Sort by").selectOption("title_desc");
  await page.waitForFunction(() => document.querySelector(".tile strong")?.textContent === "Colour Bars");
  ok("web: sort order changes", (await titles())[0] === "Colour Bars");
  await page.getByLabel("Sort by").selectOption("title");
  await page.waitForFunction(() => document.querySelector(".tile strong")?.textContent.startsWith("Aurora"));

  // The name at the top left is the way home.
  await page.getByRole("button", { name: "Home" }).click();
  await page.getByRole("heading", { name: "Continue watching" }).waitFor();
  ok("home: the logo goes there, and what was started is offered again", true);

  // The menu stays on screen, and takes something off the strip.
  const strip = page.locator(".shelf", { has: page.getByRole("heading", { name: "Continue watching" }) });
  const started = await strip.locator(".cell").count();
  const [given] = await (await call(page, "GET", "/continue")).json();
  const leftmost = strip.locator(".cell").first();
  await leftmost.hover();
  await leftmost.getByRole("button", { name: /^Options for/ }).click();
  await page.waitForFunction(() => document.querySelector(".entries")?.style.top);
  const [menu, view] = [await page.locator(".entries").boundingBox(), page.viewportSize()];
  ok("menus: wholly on screen", menu.x >= 0 && menu.y >= 0 && menu.x + menu.width <= view.width && menu.y + menu.height <= view.height);
  await page.screenshot({ path: `${shots}/web-menu-continue.png` });
  await page.getByRole("menuitem", { name: "Remove from Continue" }).click();
  await page.waitForFunction((before) => {
    const shelf = [...document.querySelectorAll(".shelf")].find((s) => s.querySelector("h3")?.textContent === "Continue watching");
    return (shelf?.querySelectorAll(".cell").length ?? 0) < before;
  }, started);
  ok("home: something given up on can be taken off Continue watching", true);
  // Put back: the restart checks expect something part-watched.
  await call(page, "PUT", `/items/${given.id}/progress`, { position_ms: given.position_ms, watched: false });

  await page.reload();
  await tilesReady(page);
  ok("web: stays signed in after reload", true);
  const manifest = await (await page.request.get(`${BASE}/manifest.webmanifest`)).json();
  ok("web: installable manifest", manifest.display === "standalone");
  if (FILMS) await films(page);
  if (SHOKO) await shoko(page);
  if (CONVERT) await conversion(page);
  for (const icon of [...manifest.icons.map((i) => i.src), "apple-touch-icon.png", "icon.svg", "tmdb.svg"]) {
    ok(`web: ${icon} served`, (await page.request.get(`${BASE}/${icon}`)).ok());
  }

  // Layout and sign-in at phone size. This is emulation, not an iPhone.
  const phone = await (await browser.newContext({ ...devices["iPhone 13"], defaultBrowserType: undefined })).newPage();
  await phone.goto(BASE);
  await signIn(phone);
  await tilesReady(phone);
  const width = await phone.evaluate(() => [document.documentElement.scrollWidth, innerWidth]);
  ok("phone size: no sideways scrolling", width[0] <= width[1]);
  ok("phone size: posters carry no buttons", !(await phone.locator(".quick").first().isVisible()));
  await phone.screenshot({ path: `${shots}/phone-library.png` });

  await page.getByRole("button", { name: "Sign out" }).click();
  await page.getByLabel("Username").waitFor();
  await page.reload();
  await page.getByLabel("Username").waitFor();
  ok("web: sign out is remembered", (await page.locator(".tile").count()) === 0);
  ok(`web: no page errors ${errors.join(" | ")}`, errors.length === 0);
}

async function desktop() {
  const client = spawn(DESKTOP_EXE, [], {
    env: {
      ...process.env,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=9339 --autoplay-policy=no-user-gesture-required",
      WEBVIEW2_USER_DATA_FOLDER: path.join(shots, "webview"),
    },
  });
  let cdp;
  try {
    for (let i = 0; i < 60 && !cdp; i++) {
      await sleep(500);
      cdp = await chromium.connectOverCDP("http://127.0.0.1:9339").catch(() => null);
    }
    ok("desktop client started", !!cdp);
    if (!cdp) return;
    const page = cdp.contexts()[0].pages()[0];
    const errors = watchErrors(page);
    await page.getByLabel("Server").fill(BASE);
    await page.getByLabel("Server").press("Tab");
    await signIn(page);
    await goTo(page, "TV");
    await browseAndPlay(page, "desktop");
    ok(`desktop: no page errors ${errors.join(" | ")}`, errors.length === 0);
  } finally {
    if (cdp) await cdp.close().catch(() => {});
    client.kill();
  }
}

(async () => {
  fs.mkdirSync(shots, { recursive: true });
  const browser = await chromium.launch({
    channel: process.env.BROWSER_CHANNEL || undefined,
    args: ["--autoplay-policy=no-user-gesture-required"],
  });
  try {
    ok("server health", (await (await fetch(`${BASE}/health`)).text()) === "ok");
    await browser_(browser);
    if (DESKTOP_EXE) await desktop();
  } catch (e) {
    ok("run: " + e.message.split("\n").slice(0, 8).join(" / "), false);
  } finally {
    await browser.close();
  }
})();
