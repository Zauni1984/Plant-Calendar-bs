// Google Ads assets in ../marketing/google-ads/<lang>/:
//   banner/      image ads in the standard Display sizes (≤ 150 KB each)
//   responsive/  images and logos for responsive display / app campaigns
// Built from the logo (../files) and the phone screenshots in
// ../android/store/<lang> (create those first: scripts/play-assets.mjs).
//
//   node scripts/ad-assets.mjs
import fs from "node:fs";
import path from "node:path";
import sharp from "sharp";
import puppeteer from "puppeteer-core";

const ROOT = path.resolve("../marketing/google-ads");
const MAX_BANNER_BYTES = 150 * 1024;

const TEXT = {
  de: {
    headline: "Nie wieder Gießen vergessen",
    short: "Nie wieder Gießen vergessen",
    sub: "Der Pflanzenkalender für Garten, Balkon & Hochbeet",
    cta: "Kostenlos starten",
    bullets: ["Erinnerungen zum Gießen & Düngen", "Aussaat- und Erntekalender", "Gartentagebuch mit Fotos"],
    free: "Kostenlos · ohne Werbung",
  },
  en: {
    headline: "Never forget to water again",
    short: "Never forget to water",
    sub: "The plant calendar for garden, balcony & raised beds",
    cta: "Start for free",
    bullets: ["Watering & feeding reminders", "Sowing and harvest calendar", "Garden diary with photos"],
    free: "Free · no ads",
  },
};

// Uploaded image ads (Google Ads → Display → standard sizes).
const BANNERS = [
  [300, 250], [336, 280], [250, 250], [200, 200],
  [728, 90], [970, 90], [468, 60], [320, 50], [300, 50], [320, 100],
  [160, 600], [300, 600], [970, 250],
];
// Responsive display / app campaigns: little text on the images (Google
// recommends it), logo as its own asset.
const RESPONSIVE = [
  ["landscape-1200x628", 1200, 628],
  ["square-1200x1200", 1200, 1200],
  ["portrait-960x1200", 960, 1200],
];

const dataUri = async (file, width) =>
  "data:image/jpeg;base64," + (await sharp(file).resize({ width }).jpeg({ quality: 88 }).toBuffer()).toString("base64");
const owl = "data:image/png;base64," + (await sharp("../files/2.png").resize(600, 600).png().toBuffer()).toString("base64");

const CSS = `
  * { box-sizing: border-box; margin: 0; padding: 0; }
  html, body { width: 100%; height: 100%; overflow: hidden; }
  body { font-family: "Segoe UI", Arial, sans-serif; color: #24402a; position: relative;
         background: radial-gradient(circle at 85% 15%, #e3efd9 0, transparent 45%),
                     radial-gradient(circle at 10% 95%, #e9f1df 0, transparent 40%), #fbf8f1; }
  .frame { position: absolute; inset: 0; border: 1px solid #d9e3cf; pointer-events: none; }
  .logo { border-radius: 50%; display: block; }
  .brand { font-weight: 800; color: #2c4a2a; letter-spacing: -0.01em; }
  h1 { font-weight: 800; color: #2c4a2a; line-height: 1.08; letter-spacing: -0.015em; }
  .sub { color: #4d6649; line-height: 1.3; }
  .cta { display: inline-block; background: #2c4a2a; color: #fff; font-weight: 700; border-radius: 999px; white-space: nowrap; }
  .phone { position: absolute; background: #0d1a14; border-radius: 9%/4.5%; padding: 2.2%; box-shadow: 0 10px 30px rgba(30,50,30,.28); }
  .phone img { width: 100%; height: 100%; object-fit: cover; object-position: top; border-radius: 7%/3.6%; display: block; }
  .leaf { position: absolute; opacity: .9; }
  ul { list-style: none; }
  li { color: #33502f; }
  li::before { content: "✓"; color: #5c8f3e; font-weight: 800; margin-right: .45em; }
`;

const LEAF = (x, y, s, rot, color = "#8fb67a") =>
  `<svg class="leaf" style="left:${x}px;top:${y}px;width:${s}px;height:${s}px;transform:rotate(${rot}deg)" viewBox="0 0 100 100"><path d="M50 95 C10 70 5 30 50 5 C95 30 90 70 50 95 Z" fill="${color}"/><path d="M50 92 L50 12" stroke="#fbf8f1" stroke-width="3" fill="none"/></svg>`;

const phone = (src, x, y, w) => `<div class="phone" style="left:${x}px;top:${y}px;width:${w}px;height:${Math.round(w * 1.8)}px"><img src="${src}"></div>`;

function bannerHtml(w, h, t, shots) {
  const ratio = w / h;
  if (h <= 100) {
    // Leaderboards and mobile banners: logo · text · button in one row.
    const pad = Math.max(6, Math.round(h * 0.12));
    const logo = h - pad * 2;
    const tiny = w <= 320 && h <= 50;
    const fs = tiny ? 15 : Math.min(Math.round(h * 0.3), Math.round(w / 26));
    const showSub = h >= 90 && w >= 700;
    const ctaFs = tiny ? 11 : Math.round(fs * 0.62);
    return `<div style="display:flex;align-items:center;gap:${pad}px;height:100%;padding:0 ${pad + 2}px">
      <img class="logo" src="${owl}" style="width:${logo}px;height:${logo}px">
      <div style="flex:1;min-width:0">
        <h1 style="font-size:${fs}px">${tiny ? t.short : t.headline}</h1>
        ${showSub ? `<div class="sub" style="font-size:${Math.round(fs * 0.55)}px;margin-top:4px">${t.sub}</div>` : ""}
        ${h >= 90 && w < 700 ? `<div class="sub" style="font-size:${Math.round(fs * 0.6)}px;margin-top:3px">Sowling · ${t.free}</div>` : ""}
      </div>
      ${`<span class="cta" style="font-size:${ctaFs}px;padding:${Math.round(ctaFs * 0.55)}px ${Math.round(ctaFs * 1.1)}px">${t.cta}</span>`}
    </div>`;
  }
  if (ratio < 0.6) {
    // Skyscrapers: logo, headline, bullets, phone, button.
    const s = w / 300;
    const pw = Math.round(w * (w >= 300 ? 0.62 : 0.84));
    return `<div style="padding:${Math.round(18 * s)}px;text-align:center">
        <img class="logo" src="${owl}" style="width:${Math.round(78 * s)}px;height:${Math.round(78 * s)}px;margin:0 auto">
        <div class="brand" style="font-size:${Math.round(22 * s)}px;margin-top:${Math.round(4 * s)}px">Sowling</div>
        <h1 style="font-size:${Math.round(29 * s)}px;margin-top:${Math.round(10 * s)}px">${t.headline}</h1>
        ${w >= 300 ? `<ul style="font-size:${Math.round(15 * s)}px;margin-top:${Math.round(10 * s)}px;text-align:left;display:inline-block">${t.bullets.map((b) => `<li>${b}</li>`).join("")}</ul>` : `<div class="sub" style="font-size:13px;margin-top:8px">${t.sub}</div>`}
      </div>
      ${phone(shots[0], Math.round((w - pw) / 2), Math.round(h * (w >= 300 ? 0.47 : 0.4)), pw)}
      <div style="position:absolute;left:0;right:0;bottom:0;padding:${Math.round(16 * s)}px;text-align:center;background:linear-gradient(transparent,#fbf8f1 35%)">
        <span class="cta" style="font-size:${Math.round(17 * s)}px;padding:${Math.round(10 * s)}px ${Math.round(22 * s)}px">${t.cta}</span>
        <div class="sub" style="font-size:${Math.round(12 * s)}px;margin-top:${Math.round(6 * s)}px">${t.free}</div>
      </div>${LEAF(-10, h * 0.42, 50 * s, -30)}${LEAF(w - 35 * s, h * 0.36, 44 * s, 35, "#a9c98f")}`;
  }
  if (ratio > 3) {
    // Billboard 970 × 250.
    return `<div style="position:absolute;left:36px;top:0;bottom:0;display:flex;align-items:center;gap:26px;width:620px">
        <img class="logo" src="${owl}" style="width:150px;height:150px">
        <div>
          <h1 style="font-size:36px">${t.headline}</h1>
          <div class="sub" style="font-size:18px;margin-top:8px;white-space:nowrap">${t.sub}</div>
          <div style="margin-top:16px;display:flex;align-items:center;gap:14px"><span class="cta" style="font-size:18px;padding:10px 22px">${t.cta}</span><span class="sub" style="font-size:14px">${t.free}</span></div>
        </div>
      </div>
      ${phone(shots[1], 700, 22, 118)}${phone(shots[0], 825, 46, 118)}
      ${LEAF(650, 150, 70, -40)}${LEAF(930, 10, 50, 30, "#a9c98f")}`;
  }
  // Rectangles and squares: headline on top left, phone bottom right.
  const s = w / 300;
  const pw = Math.round(w * 0.34);
  return `<div style="padding:${Math.round(14 * s)}px ${Math.round(16 * s)}px">
      <div style="display:flex;align-items:center;gap:${Math.round(7 * s)}px">
        <img class="logo" src="${owl}" style="width:${Math.round(34 * s)}px;height:${Math.round(34 * s)}px">
        <span class="brand" style="font-size:${Math.round(18 * s)}px">Sowling</span>
      </div>
      <h1 style="font-size:${Math.round((w <= 250 ? 21 : 23) * s)}px;margin-top:${Math.round(10 * s)}px;width:${Math.round(w * 0.5)}px">${t.headline}</h1>
      ${w >= 250 ? `<div class="sub" style="font-size:${Math.round(12.5 * s)}px;margin-top:${Math.round(7 * s)}px;width:${Math.round(w * 0.5)}px">${t.sub}</div>` : ""}
    </div>
    <span class="cta" style="position:absolute;left:${Math.round(16 * s)}px;bottom:${Math.round(16 * s)}px;font-size:${Math.round(13 * s)}px;padding:${Math.round(8 * s)}px ${Math.round(15 * s)}px">${t.cta}</span>
    ${phone(shots[0], w - pw - Math.round(14 * s), Math.round(h * 0.2), pw)}
    ${LEAF(w - pw - 34 * s, h * 0.55, 40 * s, -35)}`;
}

function responsiveHtml(w, h, shots) {
  // Few words: Google limits text on these images; the ad text comes from
  // the headlines/descriptions in texts.md.
  const landscape = w > h;
  const pw = Math.round(landscape ? h * 0.42 : w * 0.38);
  const ph = Math.round(pw * 1.8);
  const top = Math.round((h - ph) / 2);
  const cx = Math.round(w / 2);
  const logo = Math.round(pw * 0.62);
  return `${LEAF(cx - pw * 1.75, top + ph * 0.5, pw * 0.75, -40)}${LEAF(cx + pw * 1.1, top + ph * 0.05, pw * 0.6, 35, "#a9c98f")}${LEAF(cx + pw * 1.0, top + ph * 0.7, pw * 0.45, 70)}
    ${phone(shots[1], cx - Math.round(pw * 1.06), top + Math.round(ph * 0.05), pw)}
    ${phone(shots[0], cx + Math.round(pw * 0.02), top - Math.round(ph * 0.03), pw)}
    <img class="logo" src="${owl}" style="position:absolute;width:${logo}px;height:${logo}px;left:${cx - Math.round(pw * 1.06) - Math.round(logo * 0.45)}px;top:${top + ph - Math.round(logo * 0.55)}px;box-shadow:0 8px 24px rgba(30,50,30,.22)">`;
}

async function render(page, w, h, body) {
  await page.setViewport({ width: w, height: h, deviceScaleFactor: 1 });
  await page.setContent(`<!doctype html><html><head><meta charset="utf-8"><style>${CSS}</style></head><body>${body}<div class="frame"></div></body></html>`, { waitUntil: "load" });
  return page.screenshot({ type: "png" });
}

/** Smallest file under the limit: PNG palette first, then JPEG. */
async function compress(png, limit) {
  const candidates = [];
  candidates.push(["png", await sharp(png).png({ palette: true, quality: 90, compressionLevel: 9 }).toBuffer()]);
  for (const q of [92, 86, 80, 72, 64]) candidates.push(["jpg", await sharp(png).jpeg({ quality: q, mozjpeg: true }).toBuffer()]);
  return candidates.find(([, b]) => b.length <= limit) || candidates[candidates.length - 1];
}

const executablePath = ["C:/Program Files/Google/Chrome/Application/chrome.exe", "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe"].find((p) => fs.existsSync(p));
const browser = await puppeteer.launch({ executablePath, headless: true });
const page = await browser.newPage();
try {
  for (const [lang, t] of Object.entries(TEXT)) {
    const store = path.resolve(`../android/store/${lang}`);
    const files = fs.readdirSync(store);
    const pick = (re) => path.join(store, files.find((f) => re.test(f)));
    // Plant detail (tomato) and month calendar: no brands, no prices.
    const shots = [await dataUri(pick(/plants/), 540), await dataUri(pick(/calendar/), 540)];
    const bannerDir = path.join(ROOT, lang, "banner");
    const respDir = path.join(ROOT, lang, "responsive");
    fs.mkdirSync(bannerDir, { recursive: true });
    fs.mkdirSync(respDir, { recursive: true });

    for (const [w, h] of BANNERS) {
      const png = await render(page, w, h, bannerHtml(w, h, t, shots));
      const [ext, buf] = await compress(png, MAX_BANNER_BYTES);
      fs.writeFileSync(path.join(bannerDir, `sowling-${w}x${h}.${ext}`), buf);
      console.log(lang, `${w}x${h}`, ext, `${Math.round(buf.length / 1024)} KB`);
    }
    for (const [name, w, h] of RESPONSIVE) {
      const png = await render(page, w, h, responsiveHtml(w, h, shots));
      fs.writeFileSync(path.join(respDir, `${name}.jpg`), await sharp(png).jpeg({ quality: 88, mozjpeg: true }).toBuffer());
      console.log(lang, name);
    }
  }
  // Logos (language-neutral).
  const logoDir = path.join(ROOT, "logo");
  fs.mkdirSync(logoDir, { recursive: true });
  await sharp("../files/2.png").resize(1200, 1200).png({ compressionLevel: 9 }).toFile(path.join(logoDir, "logo-square-1200x1200.png"));
  const wide = await render(page, 1200, 300, `<div style="display:flex;align-items:center;justify-content:center;gap:40px;height:100%">
      <img class="logo" src="${owl}" style="width:240px;height:240px"><span class="brand" style="font-size:150px">Sowling</span></div>`);
  fs.writeFileSync(path.join(logoDir, "logo-landscape-1200x300.png"), await sharp(wide).png({ compressionLevel: 9 }).toBuffer());
  console.log("logos");
} finally {
  await browser.close();
}
