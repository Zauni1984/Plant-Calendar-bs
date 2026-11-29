// Google Play store assets in ../android/store/:
//   icon-512.png              app icon (512 × 512)
//   feature-graphic-<lang>.png  1024 × 500
//   <lang>/phone-N-<name>.png phone screenshots, 1080 × 1920 (9:16)
//
// Screenshots need the app (vite, http://localhost:1420) and a local backend
// with the demo accounts from seed_demo.py; the app runs in Android-app mode
// with Play Billing mocked, so the plan page shows Google Play prices.
//
//   DEMO_PW=... node scripts/play-assets.mjs            everything
//   node scripts/play-assets.mjs --graphics-only        icon + feature graphic
import fs from "node:fs";
import path from "node:path";
import sharp from "sharp";
import puppeteer from "puppeteer-core";

const OUT = path.resolve("../android/store");
// Use the production build (vite preview): no developer notes on screen.
const APP = (process.env.APP_URL || "http://localhost:4173") + "/?source=twa";
fs.mkdirSync(OUT, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// --- Icon and feature graphic ------------------------------------------------
await sharp("../desktop-ui/public/icons/icon-512.png").resize(512, 512).png({ compressionLevel: 9 }).toFile(`${OUT}/icon-512.png`);

const owl = await sharp("../files/2.png").resize(1024, 1024, { fit: "cover" }).png().toBuffer();
const logo = await sharp(owl).resize(380, 380).png().toBuffer();
const CLAIM = {
  de: ["Dein Pflanzenkalender", "Gießen · Düngen · Ernten – zur richtigen Zeit"],
  en: ["Your plant calendar", "Water · feed · harvest – at the right time"],
};
for (const [lang, [claim, sub]] of Object.entries(CLAIM)) {
  const svg = Buffer.from(`<svg width="1024" height="500" xmlns="http://www.w3.org/2000/svg">
    <rect width="1024" height="500" fill="#fbf8f1"/>
    <rect x="0" y="440" width="1024" height="60" fill="#2c4a2a"/>
    <text x="470" y="200" font-family="Segoe UI, Arial, sans-serif" font-size="92" font-weight="800" fill="#2c4a2a">Sowling</text>
    <text x="474" y="268" font-family="Segoe UI, Arial, sans-serif" font-size="38" fill="#3f6b3a">${claim}</text>
    <text x="474" y="318" font-family="Segoe UI, Arial, sans-serif" font-size="25" fill="#5b6757">${sub}</text>
  </svg>`);
  await sharp(svg).composite([{ input: logo, left: 50, top: 40 }]).png({ compressionLevel: 9 }).toFile(`${OUT}/feature-graphic-${lang}.png`);
  console.log("feature graphic", lang);
}
if (process.argv.includes("--graphics-only")) process.exit(0);

// --- Phone screenshots ---------------------------------------------------------
const PW = process.env.DEMO_PW;
if (!PW) throw new Error("set DEMO_PW");
const executablePath = ["C:/Program Files/Google/Chrome/Application/chrome.exe", "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe"].find((p) => fs.existsSync(p));
const PRICES = { sowling_basic: "0.99", sowling_pro: "5.99", sowling_nursery: "50.00" };

async function session(browser, lang) {
  const context = await browser.createBrowserContext();
  const page = await context.newPage();
  // 360 × 640 CSS pixels at 3× = 1080 × 1920.
  await page.setViewport({ width: 360, height: 640, deviceScaleFactor: 3, isMobile: true, hasTouch: true });
  await page.evaluateOnNewDocument((l, prices) => {
    localStorage.setItem("sowling_lang", l);
    localStorage.setItem("pc_web_pending_consents", JSON.stringify({ cloud_sync: true, weather: true, devices: true, billing_stripe: true }));
    localStorage.setItem("pc_install_banner_dismissed", "1");
    window.getDigitalGoodsService = async () => ({
      getDetails: async (ids) => ids.map((id) => ({ itemId: id, title: id, subscriptionPeriod: "P1M", price: { currency: "EUR", value: prices[id] } })),
      listPurchases: async () => [],
    });
  }, lang, PRICES);
  await page.goto(APP, { waitUntil: "networkidle2" });
  await sleep(1500);
  const signedIn = await page.evaluate(() => document.getElementById("openAuthModal")?.style.display === "none");
  if (!signedIn) {
    await page.evaluate(() => {
      if (document.getElementById("modalOverlay")?.style.display === "none") document.getElementById("openAuthModal")?.click();
    });
    await page.waitForSelector("#authModalEmail", { visible: true });
    await page.type("#authModalEmail", `demo-${lang}@example.test`);
    await page.type("#authModalPassword", PW);
    await page.click("#authModalLogin");
    await sleep(3500);
  }
  return page;
}

const view = (page, v) => page.evaluate((x) => document.querySelector(`[data-view="${x}"]`)?.click(), v);
async function selectTomato(page) {
  await page.evaluate(() => {
    const sel = document.getElementById("plantContextSelect");
    const opt = [...(sel?.options || [])].find((o) => /Tomat/.test(o.text));
    if (opt) { sel.value = opt.value; sel.dispatchEvent(new Event("change", { bubbles: true })); }
  });
  await sleep(600);
}
let n = 0;
async function shot(page, lang, name, scrollTo) {
  await page.evaluate((sel) => {
    document.activeElement?.blur();
    window.scrollTo(0, 0);
    if (sel) { document.querySelector(sel)?.parentElement?.scrollIntoView({ block: "start" }); window.scrollBy(0, -130); }
  }, scrollTo || null);
  await sleep(200);
  const dir = path.join(OUT, lang);
  fs.mkdirSync(dir, { recursive: true });
  n += 1;
  await page.screenshot({ path: path.join(dir, `phone-${n}-${name}.png`) });
  console.log(lang, n, name);
}

const browser = await puppeteer.launch({ executablePath, headless: true, args: ["--lang=de-DE"] });
try {
  for (const lang of ["de", "en"]) {
    n = 0;
    const page = await session(browser, lang);
    await selectTomato(page);
    await view(page, "calendar"); await sleep(800);
    await page.evaluate(() => document.getElementById("timelineModeWeek")?.click());
    await sleep(1200);
    await shot(page, lang, "week");
    await page.evaluate(() => document.getElementById("timelineModeMonth")?.click());
    await sleep(1000);
    await shot(page, lang, "calendar");
    await view(page, "plants"); await sleep(1200);
    await shot(page, lang, "plants");

    // Feeding log with garden fertilizers.
    await view(page, "calendar"); await sleep(600);
    await page.evaluate(() => document.querySelector('[data-fab-action="log"]').click());
    await sleep(500);
    await page.evaluate(() => {
      const sel = document.getElementById("logType");
      sel.value = "feeding"; sel.dispatchEvent(new Event("change"));
      const plant = document.getElementById("logPlantSelect");
      const tomato = [...plant.options].find((o) => /Tomat/.test(o.text));
      if (tomato) plant.value = tomato.value;
      const set = (row, k, v) => { row.querySelector(`[data-feed="${k}"]`).value = v; };
      let row = document.querySelector("#logFeeds [data-feed-row]");
      set(row, "brand", "Neudorff"); set(row, "product", "Azet TomatenDünger"); set(row, "amount", "10");
      document.querySelector("#logFeeds [data-feed-add]").click();
      row = document.querySelectorAll("#logFeeds [data-feed-row]")[1];
      set(row, "brand", "Selbstgemacht"); set(row, "product", "Brennnesseljauche"); set(row, "amount", "100");
      document.getElementById("logWaterLiters").value = "2";
      document.getElementById("logText").value = "";
    });
    await sleep(300);
    await shot(page, lang, "feeding");
    await page.evaluate(() => document.getElementById("modalCancel").click());

    await view(page, "billing"); await sleep(2500);
    await shot(page, lang, "plans", '[data-plan-action="pro"]');
    await page.browserContext().close();
  }
} finally {
  await browser.close();
}
