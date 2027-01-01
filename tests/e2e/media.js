// Synthesises short WebM files with the browser's own encoder: node media.js <dir>
const { chromium } = require("playwright-core");
const fs = require("fs"), path = require("path");

(async () => {
  const browser = await chromium.launch({ channel: process.env.BROWSER_CHANNEL || undefined });
  const page = await browser.newPage();
  const b64 = await page.evaluate(async () => {
    const canvas = Object.assign(document.createElement("canvas"), { width: 320, height: 180 });
    const g = canvas.getContext("2d");
    const recorder = new MediaRecorder(canvas.captureStream(25), { mimeType: "video/webm;codecs=vp8" });
    const parts = [];
    recorder.ondataavailable = (e) => parts.push(e.data);
    const done = new Promise((r) => (recorder.onstop = r));
    recorder.start();
    for (let i = 0; i < 150; i++) {
      g.fillStyle = `hsl(${i * 3},60%,40%)`;
      g.fillRect(0, 0, 320, 180);
      g.fillStyle = "#fff";
      g.font = "40px sans-serif";
      g.fillText("frame " + i, 80, 100);
      await new Promise((r) => setTimeout(r, 40));
    }
    recorder.stop();
    await done;
    const bytes = new Uint8Array(await new Blob(parts).arrayBuffer());
    let s = "";
    for (const b of bytes) s += String.fromCharCode(b);
    return btoa(s);
  });
  await browser.close();

  const names = ["Aurora Test/Aurora S01E01", "Aurora Test/Aurora S01E02", "Aurora Test/Aurora S01E03", "Borealis Test/Borealis S01E01", "Colour Bars"];
  names.forEach((name, i) => {
    const file = path.join(process.argv[2], name + ".webm");
    fs.mkdirSync(path.dirname(file), { recursive: true });
    // Different lengths, so each file has its own identity.
    fs.writeFileSync(file, Buffer.concat([Buffer.from(b64, "base64"), Buffer.alloc(i + 1)]));
  });
  // Films of one series, for collections.
  ["Moon One", "Moon Two"].forEach((name, i) => {
    const file = path.join(process.argv[2], "..", "films", name + ".webm");
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, Buffer.concat([Buffer.from(b64, "base64"), Buffer.alloc(40 + i)]));
  });
  // A second folder, laid out as an anime collection.
  ["Comet A/Comet 01", "Comet B/Comet II 01"].forEach((name, i) => {
    const file = path.join(process.argv[2], "..", "anime", name + ".webm");
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, Buffer.concat([Buffer.from(b64, "base64"), Buffer.alloc(20 + i)]));
  });
})();
