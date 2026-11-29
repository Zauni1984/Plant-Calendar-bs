# Sowling im Google Play Store

Die Android-App ist eine **Trusted Web Activity (TWA)**: eine kleine
Android-Hülle, die app.sowling.com im Vollbild anzeigt. Updates der Web-App
sind sofort in der Android-App, ohne neuen Store-Upload. Abos laufen in der
Android-App über **Google Play Billing** (Pflicht laut Play-Richtlinien);
Stripe-Checkout, Rechnungen und der Kauf der Desktop-App sind dort
ausgeblendet.

```
Android-App (TWA, com.sowling.app)
  └─ app.sowling.com/?source=twa ─ erkennt die Android-App
       ├─ Digital Goods API: Preise, laufende Käufe
       └─ Payment Request: Play-Kaufdialog → purchaseToken
             └─ POST api.sowling.com/play/verify ─ prüft bei Google, bestätigt
                (acknowledge), schaltet den Tarif frei
Google Play ─ Pub/Sub ─ POST api.sowling.com/play/rtdn?token=… (Verlängerung,
              Kündigung, Ablauf, Erstattung)
```

## 1. Entwicklerkonto (einmalig)

1. **D-U-N-S-Nummer** für die BlockSocial UG beantragen (kostenlos über
   Google bzw. Dun & Bradstreet, dauert einige Tage bis Wochen).
2. Unter play.google.com/console ein **Organisationskonto** anlegen
   (25 US-$ einmalig). Organisationskonten brauchen **keinen** 14-tägigen
   Test mit 12 Testern – private Konten schon.
3. Zahlungsprofil (Händlerkonto) einrichten, damit Abos verkauft werden können:
   Bankverbindung, USt-IdNr. DE354082556.

## 2. App in der Play Console anlegen

- App-Name: **Sowling – Pflanzenkalender**, Standardsprache Deutsch, „App“,
  „Kostenlos“ (mit In-App-Käufen).
- **Paketname: com.sowling.app** (unveränderlich, muss zu
  `android/twa-manifest.json` und `GOOGLE_PLAY_PACKAGE_NAME` passen).

## 3. Abos anlegen (Monetarisieren → Abos)

| Produkt-ID | Tarif | Basis-Abo | Preis DE |
|---|---|---|---|
| `sowling_basic` | Basic | monatlich, automatisch verlängernd | 0,99 € |
| `sowling_pro` | Pro | monatlich, automatisch verlängernd | 5,99 € |
| `sowling_nursery` | Gärtnerei | monatlich, automatisch verlängernd | 50,00 € |

Die IDs sind im Code fest (`backend/src/services/google_play.rs`,
`desktop-ui/src/play-billing.js`). Bitte die Basis-Abos **aktivieren**.
Google behält eine Servicegebühr ein (für Abos derzeit 15 %).

## 4. Backend mit Google verbinden

1. Play Console → **Einstellungen → API-Zugriff**: mit einem Google-Cloud-
   Projekt verknüpfen.
2. In der Google Cloud Console: **Google Play Android Developer API**
   aktivieren, ein **Dienstkonto** anlegen, JSON-Schlüssel herunterladen.
3. Play Console → **Nutzer und Berechtigungen**: die E-Mail des Dienstkontos
   einladen, Rechte „Finanzdaten ansehen“ und „Bestellungen und Abos
   verwalten“ für die App.
4. Schlüssel auf den Server legen (nie ins Git):
   ```
   /opt/sowling/deploy/secrets/google-play.json
   ```
   und in `/opt/sowling/deploy/.env`:
   ```
   GOOGLE_PLAY_SERVICE_ACCOUNT_FILE=/run/secrets/sowling/google-play.json
   GOOGLE_PLAY_PACKAGE_NAME=com.sowling.app
   GOOGLE_PLAY_RTDN_TOKEN=<openssl rand -hex 24>
   ```
5. `docker compose up -d --build backend` – im Log steht dann nicht mehr
   „Google Play purchases are refused“.

## 5. Echtzeit-Benachrichtigungen (RTDN)

1. Google Cloud → **Pub/Sub**: Thema `play-rtdn` anlegen. Dem Konto
   `google-play-developer-notifications@system.gserviceaccount.com` die Rolle
   **Pub/Sub-Publisher** für das Thema geben.
2. Abo (Subscription) zum Thema anlegen, Typ **Push**, Endpunkt:
   `https://api.sowling.com/play/rtdn?token=<GOOGLE_PLAY_RTDN_TOKEN>`
3. Play Console → **Monetarisieren → Monetarisierungseinrichtung**: Thema
   `projects/<projekt>/topics/play-rtdn` eintragen, „Testbenachrichtigung
   senden“.

Ohne RTDN funktioniert es auch: das Backend prüft stündlich alle Abos, die
bald ablaufen. Mit RTDN wirken Kündigungen und Erstattungen sofort.

## 6. Android-App bauen (Bubblewrap)

Voraussetzungen: Node.js, dann `npm i -g @bubblewrap/cli` (lädt beim ersten
Start JDK und Android-SDK selbst herunter).

```
cd android
bubblewrap init --manifest https://app.sowling.com/manifest.webmanifest
```

Die Fragen so beantworten wie in `android/twa-manifest.json` (Domain
app.sowling.com, Start-URL `/?source=twa`, Paket com.sowling.app,
**Play Billing: ja**, Benachrichtigungen: ja). Den **Signaturschlüssel**
erzeugt Bubblewrap dabei (`android.keystore`, Alias `sowling`).
**Passwörter und Schlüsseldatei sicher aufbewahren** (Passwort-Manager +
Backup) – ohne sie gibt es keine Updates mehr. Die Datei steht in
`android/.gitignore` und kommt nie ins Git.

Danach die mitgelieferte `twa-manifest.json` übernehmen und bauen:

```
bubblewrap update
bubblewrap build
```

Ergebnis: `app-release-bundle.aab` (für Play) und `app-release-signed.apk`
(zum direkten Testen auf dem Handy). Bei jedem Update `appVersionCode` in
`twa-manifest.json` um 1 erhöhen.

## 7. Digital Asset Links (Vollbild ohne Adressleiste)

1. AAB in der Play Console hochladen (zuerst **interner Test**).
2. Play Console → **Testen und veröffentlichen → App-Integrität**: den
   SHA-256-Fingerabdruck des **App-Signaturschlüssels** kopieren; dazu den des
   eigenen Upload-Schlüssels (`bubblewrap fingerprint` oder
   `keytool -list -v -keystore android.keystore`).
3. In `/opt/sowling/deploy/.env`:
   ```
   ANDROID_CERT_SHA256=AA:BB:…,CC:DD:…
   ```
4. `docker compose up -d --build web`, prüfen:
   `https://app.sowling.com/.well-known/assetlinks.json`
   (Google-Prüfer: developers.google.com/digital-asset-links/tools/generator).

Stimmen die Fingerabdrücke nicht, zeigt die App oben eine Adressleiste.

## 8. Testen

- **Interner Test** in der Play Console, eigene Google-Konten als Tester und
  unter **Einstellungen → Lizenztests** eintragen: Käufe sind dann
  Testkäufe (werden nicht abgerechnet, Abos laufen in Minuten ab).
- Prüfen: Abo kaufen → Tarif in der App aktiv, im Admin-Bereich sichtbar;
  in Google Play kündigen → läuft bis zum Ende; App neu installieren → Abo
  wird automatisch wiederhergestellt.
- Außerhalb des Play Stores (APK direkt installiert) funktioniert Play
  Billing nur mit `chrome://flags/#enable-debug-for-store-billing`.

## 9. Store-Eintrag

Grafiken liegen in `android/store/` (neu erzeugen:
`DEMO_PW=… node website/scripts/play-assets.mjs`):

- `icon-512.png` – App-Symbol 512 × 512
- `feature-graphic-de.png` / `-en.png` – Vorstellungsgrafik 1024 × 500
- `de/`, `en/` – Smartphone-Screenshots 1080 × 1920

Texte: `android/store/listing.md`. Pflichtangaben:

| Feld | Wert |
|---|---|
| Datenschutzerklärung | https://sowling.com/datenschutz/ |
| Konto löschen (Web-Link) | https://sowling.com/konto-loeschen/ |
| E-Mail für Nutzer | service@sowling.com |
| Website | https://sowling.com |
| Kategorie | Lifestyle (alternativ: Haus & Garten) |
| Werbung | nein |
| Zielgruppe | ab 18 (Konto bestätigt Volljährigkeit) |

### Datensicherheit (Formular „Datensicherheit“)

Daten werden **verschlüsselt übertragen** (HTTPS). Nutzer können die
**Löschung beantragen** (in der App und über die Web-URL). Keine Weitergabe an
Dritte zu Werbezwecken, kein Tracking.

| Datentyp | Erhoben | Zweck | Optional |
|---|---|---|---|
| E-Mail-Adresse | ja | Kontoverwaltung, App-Funktionen | nein (für Konto) |
| Nutzer-IDs | ja | Kontoverwaltung | nein |
| Kaufverlauf | ja | App-Funktionen (Tarif freischalten) | ja |
| Fotos | ja | App-Funktionen (Pflanzentagebuch) | ja |
| Ungefährer Standort | ja, nur wenn ein Ort für Wetter eingetragen wird | App-Funktionen (Wetter) | ja |
| Sonstige nutzergenerierte Inhalte (Pflanzen, Notizen) | ja | App-Funktionen | nein |
| Absturz-/Diagnosedaten | nein | – | – |

Zahlungsdaten erhält nur Google, nicht wir.

### Einstufung (IARC-Fragebogen)

Keine Gewalt, keine sexuellen Inhalte, keine Glücksspiele, kein
Nutzer-zu-Nutzer-Austausch, keine Standortweitergabe → erwartet „USK ab 0“ /
„PEGI 3“. Die App enthält **keine** Inhalte zu Drogen; Düngermarken und
Phasen wie „Trocknen“ sind allgemeine Gartenbegriffe.

### Richtlinien-Hinweise

- In der Android-App wird **nur** über Google Play verkauft; keine Links zu
  Stripe oder zum Kauf auf der Webseite (erledigt in der App).
- **Gutscheine**: Einlösen kostenloser Werbe-Gutscheine ist erlaubt; verkaufte
  Gutscheine in der App einzulösen könnte Google als Umgehung von Play
  Billing werten – Gutscheine nur als Aktion verschenken.
- **Ziel-API-Level**: Bubblewrap setzt das aktuelle Level; vor jedem Update
  `bubblewrap update` ausführen.

## 10. Recht

- AGB 4.4, 5.3, 6.2, Widerrufsbelehrung und Datenschutz 4.12 decken Käufe
  über Google Play ab (Stand 27.11.2026). **Anwaltlich prüfen lassen**,
  insbesondere das Zusammenspiel von Widerruf und Google-Erstattungen.
- Für Google-Käufe erstellen wir keine Rechnungen (Google ist Verkäufer
  gegenüber dem Kunden und führt die Umsatzsteuer ab); Auszahlungsberichte
  von Google an die Steuerberatung geben.
