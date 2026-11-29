// Writes dist/.well-known/assetlinks.json for the Android app (TWA).
//
// Android only opens app.sowling.com full-screen (without a browser bar) when
// this file lists the SHA-256 fingerprints of the app's signing certificates:
// the Play App Signing key (Play Console → Test and release → App integrity)
// and, for testing builds you install yourself, the upload key.
//
//   ANDROID_CERT_SHA256="AA:BB:...,CC:DD:..." node scripts/write-assetlinks.mjs
//
// Without fingerprints no file is written (the web app works as before).
import fs from "node:fs";
import path from "node:path";

const PACKAGE = process.env.ANDROID_PACKAGE || "com.sowling.app";
const raw = process.env.ANDROID_CERT_SHA256 || "";
const fingerprints = raw.split(/[\s,;]+/).map((s) => s.trim().toUpperCase()).filter(Boolean);
const valid = /^([0-9A-F]{2}:){31}[0-9A-F]{2}$/;
for (const f of fingerprints) {
  if (!valid.test(f)) {
    console.error(`ANDROID_CERT_SHA256: not a SHA-256 fingerprint: ${f}`);
    process.exit(1);
  }
}
if (!fingerprints.length) {
  console.log("assetlinks.json: no ANDROID_CERT_SHA256 set, skipped");
  process.exit(0);
}
const dir = path.resolve("dist/.well-known");
fs.mkdirSync(dir, { recursive: true });
const body = [{
  relation: ["delegate_permission/common.handle_all_urls"],
  target: { namespace: "android_app", package_name: PACKAGE, sha256_cert_fingerprints: fingerprints },
}];
fs.writeFileSync(path.join(dir, "assetlinks.json"), JSON.stringify(body, null, 2) + "\n");
console.log(`assetlinks.json: ${fingerprints.length} fingerprint(s) for ${PACKAGE}`);
