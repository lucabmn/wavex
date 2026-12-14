# Wavex 3.0.0 auf dem Desktop bauen und abnehmen

**Stand vom 12. Dezember 2026** — Die beiden Node-Gruppen `scripts/tests/desktop-packaging.test.mjs` und `scripts/tests/linux-release.test.mjs` bestanden lokal zusammen 54 von 54 Fällen. `scripts/tests/windows-signing.ps1` prüfte die Signierung mit Attrappen, darunter fünf Ablehnungen und drei Prüfsummen. Echte Installer, Signaturen, Systemanmeldungen und Desktop-Sitzungen sind offen. macOS ist weder gebaut noch geprüft. Auch S1, der Versuch mit einer echten lokalen MicroVM, steht noch aus.

## 1. Die Läufe trennen

**Stand 13. Dezember 2026.** Der Verbund aus mehreren Rechnern mit getrennten Testkonten und echter Anmeldung (Abschnitte 6 und 7) ist auf die Zeit nach dem Release verschoben. Desktop-Fenster, Installation, Autostart, native Mac- und Linux-Pakete, Authenticode, Notarisierung und S1 bleiben ungeprüft. Es gibt keine Freigabe zur Auslieferung.

**Lokale Reihenfolge ohne Zukäufe** — Nur vorhandene Werkzeuge und lokal verfügbare Abhängigkeiten verwenden. Externe Verbindungen sperren. Keine Käufe, Abos, Cloud-Ressourcen oder echten Dienste einschließlich Composio nutzen. Fehlt eine Voraussetzung oder blockiert ein Systemschutz, den Fall offenlassen.

1. Zuerst das Windows-Prüfarchiv aus Abschnitt 2 nur statisch prüfen. Für den Installertest ein eigenes unsigniertes Setup ohne `-SigningCertificateThumbprint` und `-TimestampUrl` bauen und prüfen. Erst dann Abschnitt 3 auf dem isolierten Testsystem durchführen.
2. Auf einem geeigneten Test-Mac nach Abschnitt 4 ad hoc bauen. Für App und Archiv allein `ZGX_DMG=0` beim Skriptaufruf setzen. Dann entfallen DMG und `dmgbuild`. `CODESIGN_IDENTITY` und alle `NOTARY_*` weglassen, `WAVEX_SIGN_HYPERVISOR=0` belassen. Unter Linux zuerst das lokale Archiv aus Abschnitt 5 prüfen.
3. Für die Vorprobe aus Abschnitt 8 auf macOS oder Linux nur `MODE=local` mit Mock und lokalem Test-Vault verwenden. Die installierte App und produktive Profile bleiben außen vor. Keine dieser Proben ersetzt den signierten S1-Build. Fehlt eine bereits autorisierte Signiermöglichkeit, bleibt dieser Nachweis offen.

Alle Befehle sind für spätere, manuell freigegebene Läufe ab dem Stamm einer separaten Testkopie bestimmt. Verwende pro Variante ein zurücksetzbares System mit leerem Profil, vorab bereitgestellten Werkzeugen und Abhängigkeiten. Sichere den Ausgangszustand vor der Installation. Auf dem Arbeitsrechner bleibt alles unverändert. Kein Agent installiert etwas, ändert Systemfunktionen oder startet einen Rechner neu.

| Lauf | Umgebung und Grenze |
| --- | --- |
| Paket und Installation | Ausgehendes Netz einschließlich Updates, Anmeldung und Telemetrie sperren. Die Paketskripte bauen die Oberfläche mit `--features beta`, auch für 3.0.0. Damit erzwingt `apps/zgx/src/auth.rs` die Produktionskonfiguration. Ein Testfeed ändert nur den Updatepfad. Keine Anmeldung mit diesen Paketen. |
| Angemeldeter Desktop | Separater Build ohne Feature `beta`, zwei Testcomputer A und B, synthetische Konten und eigene Test-Edge. Richte Ziele und Daten nach Abschnitt 3 von [Handy und gemeinsame Abnahme](handy-und-abnahme.md) ein. Auch die Standardziele eines Entwicklungsbuilds sind ungeeignet. |
| Paket mit abgeschlossener Einrichtung | Für Einstellungen nach dem Onboarding, Dock beim Anmelden und Toast mit Chatbezug ist ein eigens vorbereiteter, vollständig offline nutzbarer Testbestand im Paket nötig. Fehlt er, sind diese Fälle **blockiert**. Keine Sitzungen kopieren und die Netzsperre nie aufheben. Der Entwicklungsbuild allein belegt weder Autostart noch Zweitstart des Pakets. |
| S1 | Eigener Wartungstermin nach den übrigen Läufen mit Administrator, Wiederherstellungspunkt und Zeit für den 24-Stunden-Vergleich. |

Pro Fall Datum, System, Architektur, Quellstand, Paketname, SHA-256, Ausgangszustand, Handlung, Soll, Ist und **bestanden / fehlgeschlagen / blockiert** festhalten. Nur Gerätealias und synthetische Testmarken verwenden. Keine Schlüssel, Codes, Profilpfade, Rohprotokolle oder Kontodaten übernehmen. Bei unklarer Zielwahl, unerwartetem Netzzugriff, fremdem Bestand, Rechteausweitung oder abweichender Prüfsumme sofort stoppen. Den betroffenen Lauf isolieren und zurücksetzen. Nur unabhängige Fälle fortsetzen.

## 2. Windows-Paket bauen und prüfen

Nutze PowerShell 7 auf Windows 11 mit Rust stable für MSVC, Visual Studio C++ Build Tools, CMake, Git, Windows SDK samt `fxc.exe`, `robocopy` und Inno Setup 6 mit `ISCC.exe`. Auf ARM64 zusätzlich LLVM mit `clang` im Suchpfad vorsehen. Bei Bedarf `GPUI_FXC_PATH` auf den vollständigen SDK-Pfad zu `fxc.exe` setzen. Baue App und Engine aus demselben Stand. Verwende für jede Variante ein eigenes leeres Ausgabeverzeichnis in einer frischen Baukopie. Das Skript ersetzt gleichnamige Dateien.

### Ohne Signatur

Das Beispiel verwendet eine absichtlich nicht erreichbare HTTPS-Adresse. Das Skript akzeptiert keinen HTTP-Feed. Ein Online-Update gehört nicht zu diesem Lauf.

```powershell
$ErrorActionPreference = 'Stop'
$env:LUAU_CXXFLAGS = '-DNDEBUG'
$version = (Select-String -Path Cargo.toml -Pattern '^version = "([^"]+)"' | Select-Object -First 1).Matches.Groups[1].Value
if ($version -ne '3.0.0') { throw 'Falsche Workspace-Version' }
$env:WAVEX_ENGINE_VERSION = $version
cargo build --release --locked -p wavex --bin wavex
if ($LASTEXITCODE -ne 0) { throw 'Engine-Bau fehlgeschlagen' }
$paket = @{
    ReleasesUrl = 'https://updates.invalid/releases'
    ZgxVersion = $version
    ZgxEngine = (Resolve-Path -LiteralPath 'target/release/wavex.exe').Path
}
./scripts/package-windows.ps1 @paket
```

Hier ist `wavex.exe` die Eingabe für die Engine. Das Skript baut `wavex-zgx.exe` selbst. Ohne `-ZgxVersion` und `-ZgxEngine` entsteht nur das CLI-Paket. Bei Versionsfehlern, Staging-Markierungen, Luau-Assertions oder fehlendem Inno-Compiler anhalten. Ein schon vorhandenes ZIP belegt keinen erfolgreichen Setup-Bau.

### Mit Authenticode

Im zweiten Lauf den Block bis einschließlich `$paket` wiederholen und die letzte Zeile ersetzen. Erforderlich sind `signtool.exe` im Suchpfad und ein bereits autorisiertes Codesignaturzertifikat im Zertifikatspeicher des Testbenutzers. `$fingerabdruck` steht für dessen zuvor geprüften Fingerabdruck aus genau 40 Hexzeichen ohne Leerzeichen.

```powershell
if ($fingerabdruck -notmatch '\A[0-9a-fA-F]{40}\z') { throw 'Zertifikat prüfen' }
./scripts/package-windows.ps1 @paket -SigningCertificateThumbprint $fingerabdruck
```

Nur bei separat freigegebenem Test-Zeitstempeldienst zusätzlich `-TimestampUrl $zeitstempelUrl` an diesen Aufruf anhängen. Das Skript akzeptiert eine absolute HTTP- oder HTTPS-Adresse und verweigert einen Zeitstempel ohne Zertifikat. Nutze im Test HTTPS. Ohne geeigneten Dienst bleibt der Zeitstempelnachweis offen. `/sha1` wählt das Zertifikat aus, Datei und optionaler Zeitstempel verwenden SHA-256. Das Skript signiert und prüft mit `verify /pa` erst die bereitgestellten Kopien von App und Engine, dann nach Inno Setup die Setup-EXE. Bei einem Fehler nichts davon installieren.

### Artefakte vor der Übergabe

Verwende für Toolchain, Cargo-Quellen, Build und Checkout neutrale Pfade außerhalb von Benutzerprofilen. Prüfe vor der Weitergabe alle EXE-Dateien statisch auf eingebettete Profilpfade. Neben Rust können auch Transkriptionsbibliotheken über `__FILE__` solche Pfade einbetten.

Für x64 gilt `x86_64`, für Windows ARM64 `aarch64`. Der folgende Vergleich gilt für die stabile Version. Bei `-beta.N` entfallen die einzelne EXE und das lokale Manifest. Das Installertestskript akzeptiert nur stabile Versionsnamen.

```powershell
$arch = 'x86_64'
$basis = "wavex-$version-windows-$arch"
$ordner = 'target/package'
$manifest = Get-Content -Raw -LiteralPath "$ordner/manifest.json" | ConvertFrom-Json
if ($manifest.version -ne $version) { throw 'Manifestversion falsch' }
foreach ($datei in @("$basis.exe", "$basis.zip", "$basis-setup.exe")) {
    $hash = (Get-FileHash -LiteralPath "$ordner/$datei" -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($hash -cne $manifest.files.$datei.sha256) { throw "SHA-256 falsch für $datei" }
    "$datei  $hash"
}
```

1. Vergleiche die Prüfsummen nach dem Transport erneut mit dem getrennt aufbewahrten Bauprotokoll. Ein mitgeliefertes Manifest allein beweist die Herkunft nicht.
2. Entpacke das ZIP in einen leeren Testordner. Prüfe `wavex.exe`, `wavex-update.json` mit dem erwarteten `releases_url`, Lizenzen und `beta\3.0.0\` mit `ui`, `plugins-builtin` und `engine\wavex.exe`. Die einzelne EXE dient alten Updatern und kann das ZIP nachladen. Für die Installation ausschließlich die Setup-Datei verwenden.
3. Kontrolliere App und Engine aus dem ZIP, einzelne EXE und Setup mit `Get-AuthenticodeSignature -LiteralPath $pfad` je Datei. Ohne Signatur erwarte `NotSigned`. Mit Signatur erwarte `Valid`, den gewählten `SignerCertificate.Thumbprint` und bei bestelltem Zeitstempel ein `TimeStamperCertificate`. Eine unprüfbare Vertrauenskette bleibt offen. Keine Schutzfunktion umgehen.

#### Optionaler lokaler Zusatznachweis

Falls das Prüfarchiv samt `.zip.sha256` in einem `test-…`-Ordner unter `target/wavex-tools/run13/zip` vorliegt, prüfe es ausschließlich statisch. Nichts daraus installieren oder ausführen. Der Update-Feed `https://updates.invalid/releases` verhindert keine anderen Zugriffe auf Produktionsdienste. Eine passende Prüfsumme belegt keine Freigabe.

Ersetze `test-XXXXXX` durch den konkreten Ordnernamen des Prüflaufs.

```powershell
$name = 'wavex-3.0.0-windows-x86_64-UNSIGNED-OFFLINE-TEST.zip'
$zip = "target/wavex-tools/run13/zip/test-XXXXXX/$name"
$hash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256 -ErrorAction Stop).Hash.ToLowerInvariant()
$zeile = Get-Content -LiteralPath "$zip.sha256" -Raw -ErrorAction Stop
if ($zeile.TrimEnd() -cne "$hash  $name") { throw 'Prüfsumme oder Dateiname falsch' }
```

## 3. Installation und Rückbau unter Windows

**Vor dem ersten Setup die Netzverbindung des Testsystems trennen.** Sie bleibt auch bei Anmeldung am Betriebssystem, Upgrade, Toast-Klick, Zweitstart und Deinstallation getrennt. Keinen Login bei Wavex versuchen. Ohne vorbereiteten Offline-Testbestand bleiben die Schritte 7, 8 und 10 sowie die jeweiligen Teile von Schritt 11 offen.

### Späterer automatisierter Installationsversuch

**Warnung — Dieses Skript installiert und deinstalliert wirklich.** Es verändert Dateien, Startmenü, Protokollzuordnung, Toast-Identität, Autostart und dessen Windows-Freigabestatus im aktuellen Benutzerkonto. Nur auf einem wegwerfbaren, freigegebenen Windows-Testsystem ohne Wavex, portable Kopie, Altregistrierung oder vorhandenen gleichnamigen Autostart ausführen. Die eingebauten Prüfungen auf Uninstall-Eintrag und Run-Wert decken nur einen Teil davon ab. Bei jedem Zweifel abbrechen. `-Force` erlaubt den Lauf außerhalb von CI. Es gibt keinen Probelauf.

Erst nach Prüfung der stabilen Setup-Datei deren Pfad ausdrücklich übergeben. Ohne `-Setup` wählt das Skript den ersten Treffer. Der folgende Aufruf gilt für ein x64-Testsystem.

```powershell
./scripts/test-windows-installer.ps1 -Setup 'target/package/wavex-3.0.0-windows-x86_64-setup.exe' -Force
```

Erwarte Exitcode 0 und die PASS-Meldungen für Dateien, HTTPS-Feed, installierte Version, Registrierung, **Desktop-Autostart und Toast-Identität** sowie vollständigen Abbau der geprüften Einträge und Update-Reste. Eine Meldung über das reine Kommandozeilenpaket ist hier ein Fehler. Bei Abbruch können Dateien und Einträge zurückbleiben. Auch nach Erfolg den Ausgangszustand wiederherstellen und die Handprüfung separat beginnen.

### Handprüfung in entsperrter Sitzung

1. **Erstinstallation.** Als Standardbenutzer Setup öffnen. Es soll ohne Erhöhung und ohne Änderung von Hyper-V installieren. **Start Wavex when I sign in** ist vorgewählt, das Desktop-Symbol abgewählt. Beide Entscheidungen protokollieren und den Start am Ende zunächst abwählen.
2. **Bestand prüfen.** Unter installierten Apps steht Wavex 3.0.0. Das Startmenü enthält `Wavex.lnk` mit AppUserModelID `codes.wavex.app`. Prüfe lesend unter `HKCU\Software\Classes` die Zuordnung `wavex\shell\open\command` zu `"<Installationsordner>\wavex.exe" "%1"` sowie `AppUserModelId\codes.wavex.app` mit `DisplayName` Wavex und `IconUri` zum installierten `wavex.png`.
3. **Vorgabe annehmen.** Unter `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` muss `Wavex` den exakten Befehl `"<Installationsordner>\wavex.exe" --background` enthalten. Im Task-Manager den aktiven Start kontrollieren. Keine Werte von Hand ändern.
4. **Ohne Dock anmelden.** Testbenutzer ab- und wieder anmelden. Ohne abgeschlossenes Onboarding oder bei ausgeschaltetem Dock darf nur die Engine starten. Im Task-Manager den Pfad der Engine prüfen. Kein Hauptfenster, kein Dock, kein zusätzliches Tray-Symbol. Ein normaler Start soll die Oberfläche öffnen.
5. **Zweiter Start.** Das vorhandene Fenster verdecken und dieselbe Installation erneut über das Startmenü öffnen. Das vorhandene Hauptfenster oder die laufende Einrichtung kommt nach vorn. Keine doppelte Oberfläche und keine zweite Engine für denselben Datenbestand. Mit `wavex://open` wiederholen.
6. **Abwahl bei Installation.** Auf einer frischen Kopie den Start bei Anmeldung abwählen und optional das Desktop-Symbol wählen. Kein eigener Run-Wert, kein Start nach neuer Systemanmeldung. Das gewählte Symbol öffnet Wavex.
7. **Schalter und Windows-Entscheidung.** In einer geeigneten eingerichteten Installation **Settings → General → Start Wavex when you sign in** einschalten. Im Task-Manager deaktivieren, Einstellungen neu öffnen und **aus** erwarten. Der Run-Wert darf dabei vorhanden bleiben. Erst ausdrückliches Einschalten in Wavex hebt die Sperre auf. Ausschalten in Wavex entfernt den eigenen Eintrag.
8. **Mit Dock anmelden.** Im vorbereiteten Offline-Bestand mit mindestens einem Agent beide Schalter für Dock und Autostart einschalten. Nach neuer Systemanmeldung erscheinen Dock und Tray ohne Hauptfenster. **Open Wavex** öffnet das Hauptfenster. Die Übergabe im Geräteverbund gehört zum getrennten Lauf aus Abschnitt 6.
9. **Echter Toast ohne Chat.** Benachrichtigungen im Testprofil zulassen. Mit installiertem Paket und vorbereiteter Rust-Testkopie in einer eigenen PowerShell-Sitzung `$env:WAVEX_TOAST_AS = 'codes.wavex.app'` setzen. Den einzelnen ignorierten Test `cargo test --locked -p wavex-notify --lib a_toast_shows -- --ignored --nocapture` ausführen. Genau ein ausgeführter Test, Absender Wavex und eigenes Icon im Benachrichtigungscenter. Klicke den Toast an. `wavex://open` muss Wavex nach vorn holen. Ein grüner Test allein beweist den Klick nicht.
10. **Chat-Toast.** Im Offline-Testbestand für Chat X lokal eine Rückfrage auslösen, während Chat Y verdeckt im Hintergrund offen ist. Klicke die echte Benachrichtigung für X an. `wavex://notification/<Chat-ID>` muss genau X öffnen. Wiederhole aus dem Benachrichtigungscenter nach Schließen des Hauptfensters. Ein ungültiger Link darf keinen Chat öffnen. Ohne lokale Testquelle bleibt der Chat-Klick blockiert.
11. **Upgrade.** Auf getrennten Kopien einer älteren, freigegebenen Installation die drei Zustände aktiv, in Wavex aus und im Task-Manager deaktiviert vorbereiten. Wavex beenden und das neue Setup darüber installieren. Die Autostart-Aufgabe darf nicht erneut angeboten werden. Prüfe Version, bestehenden Testbestand, Run-Wert und Windows-Entscheidung nach erneuter Anmeldung. Teste einen bereits anderweitig belegten Namen nur mit vorbereiteter Attrappe. Setup, Schalter und Deinstallation dürfen keinen fremden Startbefehl überschreiben oder löschen.
12. **Deinstallation.** Über **Quit Wavex** beenden, laufende Testaufträge abschließen und über Windows deinstallieren. Programmdateien, `beta`, Update-Reste, gewählte Verknüpfungen, Uninstall-Eintrag, `wavex://` und Toast-Identität müssen weg sein. Nur bei passendem eigenem Run-Befehl entfernt die Deinstallation auch diesen und den zugehörigen `Explorer\StartupApproved\Run`-Wert. Nach Anmeldung darf kein eigener Start erfolgen. Separat gespeicherte Testdaten durch Zurücksetzen des Systems verwerfen.

## 4. macOS auf Apple Silicon

Signierumgebung und Test-Mac trennen. Das installierte Paket ausschließlich ohne Netzwerk starten. Ist der Schalter ohne abgeschlossene Einrichtung unerreichbar, die Anmeldeprüfung als blockiert erfassen.

### Lokal ohne Zusatzkosten

Nutze den vollständigen Checkout auf macOS 13 oder neuer mit nativer ARM64-Shell, Rust stable, Xcode 26 oder neuer mit `actool`, Zig 0.16 für Ghostty und `rsync`. Führe diesen Block im Repo-Stamm mit lokal verfügbaren Abhängigkeiten aus. Die Klammern begrenzen die Änderungen an der Umgebung auf diesen Lauf.

```bash
(
  unset CARGO_TARGET_DIR ZGX_BIN CODESIGN_IDENTITY
  unset NOTARY_KEY_PATH NOTARY_KEY_ID NOTARY_ISSUER_ID
  unset NOTARY_APPLE_ID NOTARY_APPLE_PASSWORD NOTARY_APPLE_TEAM_ID
  export LUAU_CXXFLAGS=-DNDEBUG CARGO_NET_OFFLINE=true WAVEX_SIGN_HYPERVISOR=0
  export ZGX_VERSION="$(grep -m1 '^version' Cargo.toml | sed 's/.*"\(.*\)".*/\1/')"
  export WAVEX_ENGINE_VERSION="$ZGX_VERSION" ZGX_ENGINE="$PWD/target/release/wavex-engine"
  cargo build --release --locked -p wavex --bin wavex-engine &&
    ZGX_DMG=0 CARGO_FLAGS=--locked bash scripts/package-zgx-macos.sh
)
```

Unter `target/package-zgx/` entstehen die ad hoc signierte `Wavex.app` und `wavex-3.0.0-macos-arm64-app.tar.gz`. Dafür brauchst du weder `dmgbuild` noch eine kostenpflichtige Signatur. Es gibt keine Veröffentlichung oder Notarisierung. `ZGX_DMG=0` überspringt nur die DMG-Erstellung. Die App ausschließlich offline und ohne Anmeldung prüfen. Für diesen Lauf hier stoppen.

### Separater Weg mit DMG und optionaler Developer ID

Nutze macOS 13 oder neuer, native ARM64-Shell, Rust stable, Xcode 26 oder neuer mit `actool` für das App-Icon, Zig 0.16 für Ghostty, `rsync` und Python 3 mit vorinstalliertem `dmgbuild`. Fehlt das Modul, versucht das Skript eine pip-Installation. Deshalb vorab prüfen und bei fehlender Abhängigkeit anhalten. Starte in einer sauberen Bauumgebung ohne Signatur- oder Notarvariablen, ohne `ZGX_BIN` und ohne `ZGX_DMG=0`.

```bash
export LUAU_CXXFLAGS=-DNDEBUG
export ZGX_VERSION="$(grep -m1 '^version' Cargo.toml | sed 's/.*"\(.*\)".*/\1/')"
export WAVEX_ENGINE_VERSION="$ZGX_VERSION"
export ZGX_ENGINE="$PWD/target/release/wavex-engine"
cargo build --release --locked -p wavex --bin wavex-engine &&
  CARGO_FLAGS=--locked bash scripts/package-zgx-macos.sh
```

1. **Ad hoc.** Erwarte in `target/package-zgx/` die App `Wavex.app`, `wavex-3.0.0-macos-arm64.dmg` und `wavex-3.0.0-macos-arm64-app.tar.gz`. Prüfe im Bundle `Contents/MacOS/wavex`, `Contents/MacOS/Wavex Engine`, `Contents/Resources/ui` und `plugins-builtin` sowie `Contents/Library/LoginItems/Wavex Login.app`. Im Archiv muss dieselbe App liegen.
2. **Developer ID.** Nur im separat autorisierten Signierlauf `CODESIGN_IDENTITY` auf die bereitgestellte Identität setzen und den Bau wiederholen. Die Reihenfolge ist LoginItem, Engine, App. Das Skript fordert Zeitstempel an. Ohne freigegebene Signierumgebung bleibt der Lauf blockiert. Standard ist `WAVEX_SIGN_HYPERVISOR=0`. Nur bei entsprechender Berechtigung einen weiteren Lauf mit `WAVEX_SIGN_HYPERVISOR=1` durchführen. Ohne Identität oder mit `-` muss dieser abbrechen. Nur die Engine erhält dann über `dist/macos/Wavex-Hypervisor.entitlements` den Eintrag `com.apple.security.hypervisor`.
3. **Nachweis.** Setze `app=target/package-zgx/Wavex.app`. Prüfe mit `codesign --verify --deep --strict --verbose=2 "$app"` und zeige mit `codesign -d --entitlements :- "$app/Contents/MacOS/Wavex Engine"` die Rechte an. Wiederhole die Anzeige für App und LoginItem. Belege die Identität mit `codesign -dv --verbose=4 "$app"`. Ohne gesonderte Freigabe kein Upload. Eine vollständige Belegung von `NOTARY_KEY_PATH`, `NOTARY_KEY_ID` und `NOTARY_ISSUER_ID` oder alternativ `NOTARY_APPLE_ID`, `NOTARY_APPLE_PASSWORD` und `NOTARY_APPLE_TEAM_ID` löst automatisch die Einreichung aus. Notarisierung bleibt hier offen. Bei später separat bereitgestellten notarisierten Artefakten `xcrun stapler validate` je für App und DMG prüfen.
4. **Prüfsummen.** Vergleiche `shasum -a 256 target/package-zgx/*.dmg target/package-zgx/*-app.tar.gz` mit den separat gesicherten Sollwerten der fertigen Variante. Das Paketskript erzeugt hier kein Release-Manifest. Nach Signatur oder Stapling neu messen.
5. **Anmeldeobjekt.** Auf dem Test-Mac die App in `/Applications` oder `~/Applications` kopieren und von dort öffnen. Im eingehängten DMG darf kein funktionierender Schalter vorausgesetzt werden. Unter **Settings → General** den Start bei Anmeldung aktivieren. Unter **Systemeinstellungen → Allgemein → Anmeldeobjekte** den Status von `codes.wavex.app.login` prüfen. Wenn macOS die Freigabe verlangt, muss der Schalter aus bleiben, bis die Person lokal zustimmt. Eine Systemsperre darf Wavex nicht durch Neuregistrierung umgehen.
6. **Neuanmeldung und Rückbau.** Mit freigegebenem LoginItem startet die umgebende App über `SMAppService` mit `--background` ohne Aktivierung des Hauptfensters. Prüfe, dass ein regulärer Finder-Start die Oberfläche öffnet und kein zweiter Prozess die Arbeit verdoppelt. Nach einem Bundle-Upgrade wiederholen. In Wavex ausschalten, Abmeldung und Anmeldung wiederholen, fehlenden Hintergrundstart bestätigen, App beenden und nur die Testkopie entfernen. Testsystem zurücksetzen.

## 5. Linux auf x86_64 und aarch64

Vor jeder Installation das Netz trennen, auch beim Dienstversuch und bei der grafischen Anmeldung. Nur lokal bereitgestellte Dateien verwenden. Ist der XDG-Schalter ohne abgeschlossene Einrichtung unerreichbar, den Fall als blockiert erfassen.

Nutze Bash, Rust stable, `rsync`, `tar`, `gzip`, CMake, `pkg-config` und die Entwicklungspakete aus [CONTRIBUTORS.md](../../CONTRIBUTORS.md) für X11, XCB, xkbcommon, Wayland, Fontconfig, FreeType, ALSA, Vulkan, WebKitGTK 4.1 und JSON-GLib. Für den Downloadversuch zusätzlich `curl` und `sha256sum` oder `shasum` vorsehen. Beide Installationswege in getrennten Testprofilen prüfen.

```bash
export LUAU_CXXFLAGS=-DNDEBUG
export ZGX_VERSION="$(grep -m1 '^version' Cargo.toml | sed 's/.*"\(.*\)".*/\1/')"
export WAVEX_ENGINE_VERSION="$ZGX_VERSION"
export ZGX_ENGINE="$PWD/target/release/wavex-engine"
cargo build --release --locked -p wavex --bin wavex-engine &&
  bash scripts/package-linux.sh
```

### Lokales Archiv und XDG

1. Für jede Architektur `sha256sum "target/package/wavex-$ZGX_VERSION-linux-$(uname -m).tar.gz"` mit dem separat gesicherten Sollwert vergleichen. Das Bauskript erstellt keine eigene Signatur. Mit `tar -tzf` den Inhalt prüfen. Erwarte unter demselben Basisnamen `wavex`, `wavex-engine`, `ui/`, `plugins-builtin/`, `wavex.desktop`, `wavex.png` und `install.sh`. Erst dann in ein leeres Verzeichnis entpacken und dort im Paketordner `./install.sh` als Testbenutzer starten.
2. Mit `readlink -f "$HOME/.local/bin/wavex"` das Ziel unter `~/.wavex/app/3.0.0/` über `current` prüfen. `"$HOME/.local/bin/wavex" --version` muss `wavex 3.0.0` melden. Unter `$XDG_DATA_HOME/applications/wavex.desktop` müssen `Exec` mit `%u`, `TryExec` und `Icon` auf absolute Pfade unter `current` zeigen. Prüfe auch das Icon unter `icons/hicolor/1024x1024/apps`. Bei fehlendem oder relativem Datenpfad gilt `~/.local/share`. Das enthaltene Installationsskript richtet keinen systemd-Dienst ein.
3. **KVM** in beiden Installationswegen mit `test -c /dev/kvm`, `test -r /dev/kvm` und `test -w /dev/kvm` als Testbenutzer prüfen. Bei fehlendem Zeichengerät oder fehlendem Lese- oder Schreibrecht muss der passende Hinweis erscheinen. Desktop und Headless-Betrieb bleiben möglich. Der VM-Versuch ist dann blockiert. Keine Geräteberechtigungen oder Gruppen automatisch ändern.
4. **XDG-Autostart** aus der installierten App einschalten. Prüfe `$XDG_CONFIG_HOME/autostart/codes.wavex.app.desktop`, ersatzweise `~/.config/autostart/codes.wavex.app.desktop`. Unter `[Desktop Entry]` stehen `Type=Application` und `Exec="<absoluter Pfad zu .wavex/app/current/wavex>" --background`. Nach neuer grafischer Anmeldung läuft genau eine Engine ohne Fenster, auch nach Versionswechsel über `current`. Linux hat keinen Agent-Dock-Schritt.
5. In vorbereiteten Gegenproben müssen `Hidden=true`, `X-GNOME-Autostart-enabled=false` und unpassende Sitzungsfilter über `OnlyShowIn` oder `NotShowIn` als aus erscheinen. Ein fremder Startbefehl oder Symlink darf weder überschrieben noch entfernt werden. Eigenen Autostart ausschalten, Verschwinden der eigenen Datei und Ausbleiben des Starts nach erneuter Anmeldung prüfen.

### Downloadweg und systemd

**Nur mit freigegebenem Dienstversuch.** `edge/src/install.sh` kann eine Benutzer-Unit sofort aktivieren und `loginctl enable-linger` auch über `sudo -n` versuchen. Das kann die Engine nach dem Abmelden weiterlaufen lassen. Notiere vorab `loginctl show-user "$USER" -p Linger` und `systemctl --user show wavex.service -p LoadState -p FragmentPath -p DropInPaths -p UnitFileState -p ActiveState -p MainPID`. Fehlt die Freigabe dafür, hier stoppen.

- Nutze ausschließlich einen kontrollierten Spiegel ohne Weiterleitung nach außen. Der Standardwert von `WAVEX_BASE_URL` geht an Produktion. Beispiel für einen vorbereiteten lokalen Testspiegel mit `releases/` als Unterordner ist `WAVEX_BASE_URL=file:///srv/wavex-test sh edge/src/install.sh`. Niemals ohne explizites Ziel aufrufen.
- Für einen neuen Download müssen `releases/latest.txt`, `releases/manifest-3.0.0.json` und das exakte Archiv zusammenpassen. Prüfe `version` und `files[vollständiger Dateiname].sha256` mit 64 kleinen Hexzeichen. Bei falscher Version, anderer Architektur, doppeltem Schlüssel oder geändertem Archiv muss der Lauf **vor dem Entpacken** abbrechen. Je Negativfall einen frischen Bestand ohne vorhandene Zielversion verwenden.
- Fehlende Remote-Manifeste müssen scheitern. Dieser Fall bleibt hier auf die lokalen Attrappentests beschränkt. Ein ausdrücklich gesetzter `file://`-Spiegel ohne Manifest kann bei curl-Fehler 37 mit Warnung weiterlaufen. Diesen Altfall nur separat mit vorab geprüftem Archiv testen und nicht als Integritätsnachweis werten. Bei bereits vorhandenem ausführbarem `wavex` im Versionsordner wird nur neu verlinkt. Auch dabei gibt es keine neue Downloadprüfung.
- Mit `systemctl`, `XDG_RUNTIME_DIR` und erreichbarem Benutzermanager darf nur die echte Erstinstallation bei `LoadState=not-found` und freiem Dateinamen `wavex.service` unter `$XDG_CONFIG_HOME/systemd/user` oder `~/.config/systemd/user` anlegen. Erwarte `ExecStart=%h/.wavex/app/current/wavex headless`, `enabled` und `active`. Ohne Benutzersitzung den Hinweis auf manuellen Start prüfen. XDG und Dienst sind unabhängig. Bei bereits laufender Engine darf die grafische Anmeldung keine zweite erzeugen.
- Beim Upgrade ist `try-restart` nur für die unveränderte eigene, geladene, aktivierte und laufende Unit am erwarteten Pfad ohne Drop-ins vorgesehen. Vergleiche Zustand, Datei und Prozess vor und nach dem Upgrade. Fehlende, angepasste, fremde, maskierte, verlinkte, statische, deaktivierte oder gestoppte Units bleiben erhalten beziehungsweise fehlen weiterhin. Kein erneutes Aktivieren und kein neuer Linger-Versuch.
- **Rückbau** nur für die nachweislich neu angelegte Test-Unit. Nach `systemctl --user disable --now wavex.service` ausschließlich die eigene Datei entfernen und `systemctl --user daemon-reload` ausführen. Nur wenn Linger vorher aus war und der Versuch es eingeschaltet hat, vom Administrator mit `loginctl disable-linger "$USER"` zurücksetzen lassen. Ausgangszustand einschließlich eigener Links und Desktop-Einträge durch Zurücksetzen des Testsystems wiederherstellen.

## 6. Bedienung auf echten Desktops

**Für jede Anmeldung und jeden Verbundtest nur den getrennten Aufbau ohne `beta` verwenden.** Die Paketinstallationen der Abschnitte 2 bis 5 bleiben netzisoliert. Baue in einer anderen Testkopie im Stamm mit `cargo build --locked -p wavex --bin wavex-engine` und danach in `apps/zgx` mit `cargo build --release --locked`. Entferne vorher geerbte Paketvariablen wie `WAVEX_BETA_VERSION`. Vor dem ersten Start die Test-Edge, Test-Client-ID und den lokalen Rückruf über `WAVEX_ZGX_EDGE`, `WAVEX_ZGX_WORKOS_CLIENT` und `WAVEX_ZGX_CALLBACK_PORT` prüfen. Setze `WAVEX_ZGX_ENGINE_BIN` auf die gerade gebaute Debug-Engine, `WAVEX_ZGX_ENGINE_DATA` und `WAVEX_ZGX_ENGINE_HOME` auf getrennte leere Verzeichnisse und `WAVEX_ZGX_ENGINE_PORT` auf einen freien Testport. Die Einzelheiten stehen in [Abschnitt 3 der gemeinsamen Anleitung](handy-und-abnahme.md). Nur freigegebene Testziele zulassen. Dann in `apps/zgx` mit `cargo run --release --locked` starten.

### Einrichtung, Bühne und Board

1. Durchlaufe das Onboarding einmal frisch und einmal mit einem vorbereiteten 2.x-Testbestand. Bei gezielter Auswahl unter `purpose` gehört die Einladung zum Team, GitHub zur Entwicklung und Integrationen zu Assistenten oder Team. Prüfe bei Voice auch den Zustand ohne angemeldetes Codex. Keine Konten stillschweigend verbinden.
2. Unter **Start with a team** den **Chief** und zwei weitere persönliche Agents wählen und mit **Create 3 agents** bestätigen. Ohne zusätzliche Freigabe erhält keiner Integrationen. Nach dem Start-Team erscheint auf Windows und macOS **Keep your agents in view** mit Dock standardmäßig aus. Unter Linux fehlt dieser Schritt. Beim Bestandsprofil erscheint der Nachholpfad für 3.0 nur einmal. Vorhandene Agents dürfen sich nicht verdoppeln.
3. **Agents → Office** öffnen. Prüfe die drei Sitze, den Chief an der Spitze und die farbigen Gruppen auf einem gemeinsamen Boden. Unter **Manage groups** eine Testgruppe anlegen, umbenennen und verschieben. Bühne ziehen, per Rad und Zoomtasten skalieren, Ansicht wieder einpassen. Ein Sitz muss auch nach dem Zoomen per Maus und Tastatur zum richtigen Agent führen. Bei schmalem Fenster, vielen Sitzen und hellem sowie dunklem System wiederholen.
4. Halte die Bühne auf A geöffnet. Lasse den Chief eine neue Aufgabe mit Rückfrage an einen anderen Agent delegieren. Bei freigegebenem Voice-Test über **Call**, sonst separat per Text. Prüfe den Flug der Marke zum richtigen Sitz und die Statusänderung bei Rückfrage und Abschluss. Beim ersten Laden dürfen alte Aufgaben nicht erneut fliegen. Bei reduzierter Bewegung bleiben Status und Zähler verständlich, Flug und Ring entfallen.
5. Unter **Board** erscheint der eigenständige Aufgabenchat, das Hauptgespräch bleibt außen vor. Prüfe **In progress** während der Arbeit und **Waiting for you** bei der Rückfrage. Öffne die Karte und antworte einmal. Ohne manuelle Vorgabe landet eine erledigte Aufgabe unter **Done**, eine fehlgeschlagene unter **Blocked**.
6. Zwei ruhende Karten per Ziehen, **Move to**, **Move up** und **Move down** umordnen. Mit Alt und Pfeil hoch oder runter innerhalb der Spalte, links oder rechts zwischen Spalten wiederholen. Prüfe Reihenfolge nach Filterwechsel, Wiederöffnen und Abgleich mit B. Laufende Arbeit und Rückfragen haben Vorrang vor der manuellen Spalte.
7. **Zähler gezielt prüfen.** Beginne bei null. Eine wartende Rückfrage ergibt eins. Ein zusätzlich offener Vorschlag des Chief, einen Agent anzulegen, ergibt zwei in der Seitenleiste **Agents**, im Reiter **Needs you** und im Dock. Auf der Agent-Karte zählt weiterhin nur der Chat. Wiederhole mit je einer offenen Integrations-Schreibanfrage und einer MCP-Anfrage. Jede zählt einmal. Lehne einzeln ab und prüfe den Rückgang auch auf B. Ein fehlgeschlagener Chat zählt einmal, selbst wenn er zusätzlich eine Rückfrage trägt. Ein nur abgeschlossener Chat erhöht den Zähler nicht.

### Dock und Tray

- **Windows** — Unter **Settings → General → Show the agent dock** einschalten. Prüfe den rechten Rand, Transparenz, rahmenlose Darstellung über anderen Fenstern, Chief zuerst und lesbare Hover-Karte. Verwende ein leeres Textfenster im Vordergrund. Tippe eine Marke, fahre über das Dock, klicke den Griff ohne Navigation und tippe weiter. Der Textcursor bleibt im fremden Fenster. Transparente Bereiche lassen den Klick durch. Kein eigener Dock-Eintrag in Taskleiste oder Alt+Tab. Ein bewusster Klick auf einen Agent oder den Zähler holt dagegen die richtige Ansicht nach vorn.
- **Übergabe** — Schließe bei eingeschaltetem Dock das Hauptfenster während einer harmlosen Testaufgabe. Lasse B sofort eine neue Rückfrage auslösen. Dock und Tray müssen weiterlaufen, Status und Zähler ohne verlorene oder doppelte Nachricht aktualisieren. Über **Open Wavex** wieder öffnen und mehrmals rasch wiederholen. Bei freigegebener Voice-Verbindung auch Anruf nach dem Schließen über das Dock beenden. Ohne diese Freigabe bleibt Voice offen.
- **Zwei Monitore** — Einen Bildschirm mit 100 %, den zweiten mit 150 % oder 200 % betreiben. Am Griff erst entlang des Randes, dann zur Gegenseite ziehen. Hauptfenster und primären Bildschirm wechseln, zweiten Bildschirm abziehen und erneut verbinden. Nach jeder Änderung und nach App-Neustart Erreichbarkeit, sichtbare Arbeitsfläche, Größe, Trefferflächen und Hover-Karte prüfen. Festhalten, auf welchem Monitor das Dock tatsächlich bleibt. Ein abgeschnittenes oder unerreichbares Dock ist ein Fehler.
- **Tray beenden** — Bei offenem Hauptfenster **Turn Off Dock** wählen. Leiste und Tray verschwinden, der Schalter ist aus. Wieder aktivieren, dann **Quit Wavex** wählen. Die Oberfläche endet. Bei **Keep Wavex running after you quit** darf die Engine weiterarbeiten, bei ausgeschalteter Option endet sie nach Abschluss der Chats. Diese Entscheidung unabhängig vom Start bei Anmeldung prüfen.
- **macOS** — Sichtbarkeit, Hintergrund, Größenwechsel, Fokus, Schließen und Wiederöffnen über das System-Dock auf echter Hardware prüfen. Bekannte Abweichungen zur Windows-Brücke sind möglicher Fokuswechsel beim Klick, fehlendes Tray, fehlende Hover-Karte und fehlendes Verschieben am Griff. Ergebnis je Punkt festhalten. **Linux** hat weder Agent-Dock noch dessen Tray oder Einstellung.

## 7. Team, Cloud und Konto

**Ohne Sandbox nur Codex und Muse und nur bei gegenseitigem Vertrauen aller Mitglieder.** Mitglieder können über einen Agent lokale Dateien anderer Mitglieder und Schlüssel des Team-Geräts lesen. Die Schreibbegrenzung schützt nicht vor diesem Lesen. Ausschließlich ein entbehrliches Team-Gerät mit eigenem Datenverzeichnis, synthetischen Konten und ohne persönliche Dateien verwenden. Keine echten Schlüssel auslesen lassen.

1. Unter **Settings → Devices** die Warnung in der Verwaltung und vor **Add team device** prüfen. Fehlt der Hinweis auf Vertrauen, Dateien oder lokale Schlüssel, Einrichtung abbrechen. Nur das dafür vorgesehene Testgerät mit dem einmaligen angezeigten Befehl lokal verbinden. Vorher das Ziel der Test-Engine verifizieren. Keinen Code ins Protokoll übernehmen.
2. Je einen Team-Agent mit Codex und Muse im Testbestand prüfen. Claude Code und andere Anbieter müssen abgewiesen werden, ebenso Cloud oder lokale Sandbox für Team-Agents. Getrennte Mitglieder-Chats, reine Leserechte, Nutzung und Verwaltung nacheinander prüfen. Ein untergeordneter Chat ist für das Mitglied nur lesbar. Keine fremden Threads oder persönlichen Konten in der Ansicht. Ein bestandener Oberflächentest belegt keine Dateisystemisolation.
3. Mit zwei Testmitgliedern die Lesefreigabe für jeweils eigene verbundene Konten und den sofortigen Rechteentzug nach Abschnitt 6 der [gemeinsamen Anleitung](handy-und-abnahme.md) prüfen. Nur das berechtigte Mitglied darf das Testdokument finden. Nichts davon darf im gemeinsamen Gedächtnis erscheinen. Nach Entzug muss die betroffene Verbindung sofort schließen und geschlossen bleiben.
4. **Cloud nur nach eigener Test- und Kostenfreigabe.** Zwei persönliche Cloud-Projektchats mit einem synthetischen Repository öffnen. Beide beginnen unter **Reaches → Isolated**. Eine fehlende, alte oder kontoweite Einstellung gilt nicht als Zustimmung. Nur für den ersten Chat persönlich **All devices** wählen und eine harmlose Testmarke im vereinbarten Zielchat prüfen. Zweiter Chat, neuer Entwurf und Altchat ohne gültige Einzelbestätigung bleiben isoliert. Nach Rückstellung auf **Isolated** ist jeder weitere Zugriff zu verweigern.
5. **Private Cloud-Agents und Sandboxes** erhalten nie Zugriff auf die Computer, auch nicht über eine Freigabe für einen Projektchat. Keine Übernahme beim Aufwachen oder erneuten Verbinden. Die Regel ändert die Rechte von Kurzcode-Servern nicht. Für private Cloud-Maschinen Inventar, Ablauf der Arbeitsdateien und Löschung nach Abschnitt 7 der gemeinsamen Anleitung prüfen. Ohne gesicherten Rückbau keine kostenpflichtige Maschine anlegen.
6. **Konto nur am betroffenen Gerät ändern.** Lokalen Abschluss der Anmeldung, Konto- oder Organisationswechsel, Anlegen einer Testorganisation und Abmelden jeweils auf B testen. Eine neue Organisation wird dort auch ausgewählt. Prüfe mit dem freigegebenen Testclient von A aus, dass B `CompleteSignIn`, `SelectOrg`, `CreateOrg` und `SignOut` über den Fernweg verweigert und seinen Zustand behält. Ohne geeigneten Client bleibt der Fernnachweis offen. Die fehlende Schaltfläche allein genügt nicht.

## 8. S1 bleibt ein eigener Wartungstermin

**Noch offen.** In `crates/engine/src/lib.rs` wird `sandbox::NoProvider` eingesetzt. `crates/engine/src/sandbox.rs` enthält die Hostverwaltung und die Anbieterschnittstelle. Ein einsatzfähiger lokaler Anbieter, ein geprüftes Gast-Image, automatisches Schlafen und Wecken sowie der Onboarding-Schritt `sandbox` fehlen. Die Kennung `sandbox-device-v1` im Protokoll ist kein Nachweis eines geeigneten Rechners. Keine Sandbox als betriebsbereit anbieten. W5, davon abhängige Integrationen aus W8 und W12 Schritt 2b bleiben bis zur gesonderten Entscheidung offen.

### Windows-Befund und lesende Vorabprüfung

Der vorliegende Befund vom 12. Dezember stammt aus einer nicht erhöhten Sitzung auf dem Arbeitsrechner. `HypervisorPresent` war `True`, `Microsoft-Hyper-V-All` aktiviert. `HypervisorPlatform` und `VirtualMachinePlatform` hatten jeweils `InstallState = 2` und waren deaktiviert. Weder `msb` noch `microsandbox`, `sbx`, Docker oder QEMU waren als Anwendung im Suchpfad zu finden. Das belegt weder eine nutzbare Laufzeit noch die Notwendigkeit, beide Funktionen einzuschalten.

**13. Dezember 2026, ohne Erhöhung.** Der CIM-Befund blieb gleich. Für Windows Hypervisor Platform (WHP) lieferte `WHvGetCapability(HypervisorPresent)` HRESULT 0, Länge 4 Byte und Wert 1. Für eine leere temporäre Partition gelangen `WHvCreatePartition`, `WHvSetPartitionProperty(ProcessorCount=1)`, `WHvSetupPartition` und `WHvDeletePartition`. Es wurden weder virtuelle Prozessoren noch Gast, Laufwerke oder Netz eingerichtet. Damit ist nur dieser API-Test belegt. Keine Windows-Funktion einschalten und keinen Neustart auf Verdacht durchführen.

**Nur Kandidat, keine Freigabe.** Die [Dokumentation von microsandbox v0.8.5](https://github.com/superradcompany/microsandbox/blob/v0.8.5/README.md) nennt WHP für Windows. Die SHA-256 des heruntergeladenen `microsandbox-windows-x86_64.zip` stimmte mit der veröffentlichten Prüfsumme und der [GitHub-Release-Angabe](https://github.com/superradcompany/microsandbox/releases/tag/v0.8.5) überein (`453730bfba43457fcc1b635a6c419078fe839d4175e8389bf79e53ea2ffd9922`). In den im Speicher gelesenen PE-Headern der Originaleinträge `msb.exe` und `libkrunfw.dll` war das Verzeichnis für eingebettete Authenticode-Zertifikate jeweils 0 Byte groß. Das belegt keine Vertrauenskette und sagt nichts über separat gelieferte Signaturen aus. Keine Installation und kein Start.

Die folgenden Abfragen dienen ausschließlich der späteren lesenden Vorabprüfung durch den Administrator auf dem freigegebenen Windows-11-Enterprise-Testsystem.

```powershell
Get-CimInstance -ClassName Win32_ComputerSystem | Select-Object HypervisorPresent
Get-CimInstance -ClassName Win32_OptionalFeature |
    Where-Object { $_.Name -in @('Microsoft-Hyper-V-All','HypervisorPlatform','VirtualMachinePlatform') } |
    Select-Object Name,InstallState
Get-Command -CommandType Application -Name msb,microsandbox,sbx,docker,qemu-system-x86_64,qemu-system-aarch64 -ErrorAction SilentlyContinue |
    Select-Object Name,Version
```

Ein fehlender Treffer betrifft nur den aktuellen Suchpfad. Bei unvollständiger Bestandsaufnahme den Zustand als unbekannt kennzeichnen. Auf dem Arbeitsrechner keine Erhöhung, Installation, Änderung an Windows-Funktionen, Firmware oder Startkonfiguration und keinen Neustart veranlassen.

### Entscheidung vor jeder Änderung

1. Der Administrator gleicht für **Windows 11 Enterprise, macOS arm64 und Linux** die freigegebene Versionsdokumentation von microsandbox mit Host-Architektur, Virtualisierungs-API, Signaturanforderungen, Gastarchitektur und unterstütztem Schlafmodus ab. Exakte Laufzeitversion, Prüfsumme, Bezugsquelle, Lizenz und Image-Digest vorab festhalten. Im aktuellen Stand ist keine verwendbare Version festgelegt. Ohne diesen Nachweis keine Installation und kein geratenes Startkommando.
2. Unter Windows dokumentiert der Administrator, ob genau diese Version Windows Hypervisor Platform, Virtual Machine Platform oder eine andere Voraussetzung benötigt. Ausgangszustand einschließlich virtueller Maschinen sichern. Nur die belegte fehlende Funktion darf er im freigegebenen Wartungsfenster über **Windows-Features aktivieren oder deaktivieren** ändern. Er selbst koordiniert einen nötigen Neustart und wiederholt danach die lesende Prüfung. Bei ungeklärter Firmware, fehlender Hardwareunterstützung oder entgegenstehender Richtlinie stoppen. Kein automatischer Eingriff durch Wavex, Installer oder Agenten.
3. Auf dem Mac die autorisierte Signatur und Hypervisor-Berechtigung der Engine aus Abschnitt 4 prüfen. Auf Linux den KVM-Zugriff aus Abschnitt 5 als tatsächlicher Laufzeitbenutzer nachweisen. Auf Windows die Signatur der konkreten Laufzeit und des zu prüfenden Builds kontrollieren. Für den vernetzten VM-Versuch nur einen für die Test-Edge gebauten, signierten Prüfstand verwenden. Kein Produktionspaket ans Netz lassen.
4. Scheitert der Windows-Versuch, gemäß Plan separat die dokumentierte Eignung von Docker `sbx` mit festgelegter Version prüfen oder die Windows-Variante auf Cloud-Betrieb begrenzen. Weder eine alternative Laufzeit noch Cloud ist damit freigegeben. Ein Cloud-Ergebnis ersetzt keinen lokalen S1-Nachweis.

### Echte Maschine und Rechte

- **Lokale Vorprobe mit Attrappen geprüft.** `MODE=local bash scripts/cloud-dev.sh` setzt Linux oder macOS mit Bash, `lsof`, freien Testports, lokalem Wrangler, offline verfügbaren Bauabhängigkeiten und einem eigenen `VAULT_KEK` in `edge/vault/.dev.vars` voraus. `STATE` weglassen oder einen neuen absoluten Verzeichnispfad angeben. Das Skript verbindet `wavex-zgx main` ohne `beta` mit einer eigenen `wavex headless`-Engine im Testprofil. Die lokale Edge nutzt `AUTH_MODE=dev`, `fake` und den synthetischen Zugang `USER_ID@ORG_ID`. Bei diesem persönlichen Dev-Zugang meldet `AuthStatus` die `USER_ID` als `user.id` und die `ORG_ID` als `orgId`. Ohne explizite Organisation bleibt `orgId` leer. Agent- und Projektgäste sind lokale Prozesse mit eigenem `HOME`, Datenordner und IPC-Port. Ein echter App-Lauf und der S1-Nachweis stehen aus. In einer MicroVM bezeichnet `127.0.0.1:27699` den Gast selbst. Kein `MODE=boat` und kein öffentlicher Tunnel für S1.
- **Erst nach Bereitstellung des Prüfstands** eine echte Linux-MicroVM pro Test-Agent mit festgelegtem Image, eigenem Datenträger, eigenem Benutzerverzeichnis, Datenordner und IPC-Port erzeugen. Die aus dem Gast erreichbare Test-Edge muss eindeutig von Produktion getrennt sein. Keine Host-Profile, Anmeldeverzeichnisse, Schlüsselbunde, Host-Tokens oder sonstigen privaten Laufwerke durchreichen. Nur einen ausdrücklich vorgesehenen leeren Testarbeitsordner freigeben. Eine Kontrollmarke außerhalb muss unzugänglich bleiben.
- **Registrierung.** Der berechtigte Testhost fordert über `POST /sandboxes/{org}` für `deviceId` mit Präfix `sbx-`, `parentDeviceId` und den Test-Agent einen einmaligen Code an. Nur den zurückgegebenen Wert `enroll` für den ersten Gaststart geschützt als `WAVEX_RUNNER_ENROLL` bereitstellen, im Gast `WAVEX_EDGE_URL` auf die Test-Edge setzen und dort `wavex headless` starten. Der Code gilt 15 Minuten und darf kein zweites Mal funktionieren. Keine Werte in Befehlsverlauf oder Messprotokoll übernehmen. Danach ohne Einschreibecode mit der eigenen Gastidentität starten.
- **Isolation.** Genau ein Kindgerät unter B, Zuordnung zum richtigen Agent und Arbeit im Gast nachweisen. Die Sandbox darf ihren Agent lesen, keine Agent-Daten schreiben und keinen Rechner anwählen. Mit zwei getrennten Gastbeständen prüfen, dass weder Dateien noch Sitzungen übergreifen. Zuerst eine harmlose Aufgabe mit Mock beantworten lassen. Ein Hostprozess als Ersatz macht den Fall ungültig.
- **Vault.** Vor echten Modellzügen Berechtigung je Testkonto, Agent, Gast, Anbieter und Laufzeit prüfen. Ohne Freigabe und nach Widerruf muss der nächste Zugriff scheitern. Erst bei genehmigter Testumgebung und geklärten Kosten je einen echten Codex- und Claude-Zug ausführen. Für Claude bis zur Klärung der Nutzungsrechte ausschließlich einen separaten freigegebenen Test-API-Schlüssel verwenden. Eine Vereinbarung für Cloud-Maschinen deckt lokale VMs nicht automatisch ab. Keine Hostanmeldung und niemals ein Refresh-Token im Gast, auch nicht in Logs, Abbildern oder nach dem Wecken. Bei fehlendem Nachweis stoppen und die Testfreigaben widerrufen.

### Messprotokoll je Plattform

| Prüfung | Beginn und Ende | Bestanden, wenn |
| --- | --- | --- |
| Kaltstart | Bei bereits geprüftem Image vom Startauftrag für eine neue VM bis der eingeschriebene Gast eine lokale Mock-Aufgabe annehmen kann | **unter 20 Sekunden** |
| Aufwachen | Nach nachgewiesenem Schlaf derselben VM vom Weckimpuls bis zur erneuten Annahme der Aufgabe | **unter 5 Sekunden**, gleiche Identität und Testdatei, genau eine Verarbeitung |
| Dauerlauf | Testanmeldung des Hosts vor dem ersten Zug und erneut nach mindestens 24 Stunden prüfen | Hostanmeldung ohne erneutes Anmelden gültig, Gast weiterhin ohne Hostzugangsdaten |
| Ausfall | Im freigegebenen Test nur die entbehrliche Gast-VM während eines Zugs beenden und wieder starten | Fortsetzung oder eindeutiger Fehler, kein dauerhaftes Warten und keine doppelte Wirkung |
| Widerruf | Test-Sandbox über den vorgesehenen Löschweg entfernen und erneute Verbindung prüfen | Gast beendet, Datenträger entfernt, Zuordnung und Vault-Gerät widerrufen, alte Raumverbindung gesperrt |

Für jeden Lauf Betriebssystem, Architektur, Signaturstatus, Laufzeitversion, Image-Digest, Zeitpunkte und Einzelmesswerte festhalten. Zeiten genau auf der Grenze genügen nicht. Fehlende Plattformen, fehlende echte Modellzüge oder ein ausstehender 24-Stunden-Vergleich bleiben offen. Ein bestandener Versuch ersetzt die spätere Produktabnahme von W5 nicht.

### Rückbau und gemeinsame Entscheidung

Testfreigaben und Einmalzugänge widerrufen. Nur die eigenen Gäste, Datenträger, Testverbindungen und temporären Daten entfernen. Verbliebene Geräte und laufende Prozesse kontrollieren. Der Administrator stellt ausschließlich die für diesen Versuch geänderten Funktionen und Laufzeitkomponenten auf den protokollierten Ausgangszustand zurück und prüft diesen erneut. Einen nötigen Neustart führt nur er im Wartungsfenster aus.

Die acht Schritte mit zwei Computern und einem iPhone stehen in [Handy und gemeinsame Abnahme](handy-und-abnahme.md). Dort auch die Rücknahme von Teamrechten, Cloud-Ressourcen und Testkonten abschließen. Ohne S1 und produktseitige VM-Anbindung bleiben insbesondere die Schritte 2 und 5 blockiert. Die Variante mit einem Agent direkt auf B ist als Teilabnahme auszuweisen.
