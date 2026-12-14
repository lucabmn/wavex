# Wavex 3.0.0 auf dem Handy und im Geräteverbund abnehmen

## Mobilarchiv auf dem Mac prüfen und entpacken

Lege die drei Dateien aus derselben vertrauenswürdigen Ausgabe nebeneinander ab.

- `wavex-3.0.0-mobil.tar.gz` enthält die mobilen Quellen, Bau- und Testdateien, Ressourcen, Lizenzen und diese Anleitung.
- `wavex-3.0.0-mobil.tar.gz.sha256` prüft das gesamte Archiv vor dem Entpacken.
- `wavex-3.0.0-mobil.files.sha256` enthält die Prüfsummen der 1.685 einzelnen Dateien.

Öffne Bash im Ordner der drei Dateien. Die Befehle stoppen beim ersten Fehler, auch wenn der Zielordner schon existiert. Nur weiterarbeiten, wenn beide Prüfungen für alle Einträge `OK` melden. Bei einem Fehler abbrechen und den teilweise entpackten Bestand nicht verwenden.

```bash
shasum -a 256 -c wavex-3.0.0-mobil.tar.gz.sha256 &&
  mkdir wavex-3.0.0-mobil &&
  tar -xzf wavex-3.0.0-mobil.tar.gz -C wavex-3.0.0-mobil &&
  cd wavex-3.0.0-mobil &&
  shasum -a 256 -c ../wavex-3.0.0-mobil.files.sha256
```

**Mit dem Archiv** kannst du aus dem neuen Ordner als Repo-Stamm die mobilen Apps bauen und die Offline-Demos in Abschnitt 1 und 2 ausprobieren. Für den Einstieg am Mac im iPhone-Simulator das Scheme **Wavex** mit `-demo -fast -route agents` starten (Abschnitt 1, **Bedienung ohne Anmeldung**). Für das Android-Gerät folgt der Demo-Start in Abschnitt 2. Die Werkzeuge, SDKs und externen Abhängigkeiten wie WebRTC 150.0.0, Cargo-Pakete, die Gradle-Distribution und Gradle-Abhängigkeiten musst du separat bereitstellen. Für einen Bau ohne Netz müssen sie bereits lokal vorliegen.

**Den vollständigen Checkout** brauchst du für den zusätzlichen Node-Test in Abschnitt 2, für Desktop, Verbund und Edge ab Abschnitt 3 sowie für Verweise auf Dateien außerhalb des Archivs, etwa die CI-Workflows, `apps/ios/README.md` und die Desktop-Anleitung. Bleibe bis zur Veröffentlichung bei den Offline-Demos ohne Zusatzkosten. Die echte Verbund-Anmeldung ist erst danach vorgesehen.

Das Handy steuert entfernte Geräte. Die Arbeit läuft auf dem gewählten Computer oder einer eigens gebuchten Cloud-Maschine. Für den ersten Durchgang genügen die Offline-Demos. Für die Abnahme brauchst du zwei Computer A und B und ein echtes iPhone. iPad, Android und ein separater 2.x-Client ergänzen den Vergleich.

**Stand vom 12. Dezember 2026** — Zuletzt bestanden lokal 217 Tests in `wavex-client` und 112 in `wavex-mobile`, jeweils ein Test blieb ignoriert. Das sind Rust-Ergebnisse. Swift und Kotlin, die Geräte, APNs und der echte Verbund sind noch ungeprüft. Ohne S1 bleiben die Schritte 2 und 5 der vollständigen Abnahme blockiert.

## Vor jedem Lauf

- [ ] Verwende nur eine dafür freigegebene, isolierte Testumgebung mit leerem Profil je Gerät, eigener Arbeitskopie, Testdaten und gesperrten Produktionszielen. Auch Pakete und Werkzeuge nur aus freigegebenen Quellen beziehen. Die Befehle beginnen im Repo-Stamm und setzen Bash voraus, wenn nichts anderes angegeben ist.
- [ ] Halte externe Dienste zunächst gesperrt. Gib jeden benötigten Testdienst, jedes Gerät und mögliche Kosten vor dem betreffenden Abschnitt gesondert frei. Ohne Freigabe den Fall als **blockiert** eintragen. Keine Anmeldung an privaten Konten, keine Release- oder Deployment-Workflows auslösen.
- [ ] Notiere pro Fall Version, Plattform, Gerätealias, Uhrzeit, Soll, Ist und Ergebnis **bestanden / fehlgeschlagen / blockiert**. Verwende eindeutige Testwörter wie `B-01`. Keine Schlüssel, Tokens, Anmeldecodes, Push-Adressen, unveränderten Logs oder Gesprächsinhalte ins Protokoll übernehmen.
- [ ] Bei falschem Mandanten, unklarem Ziel, fremden Daten, ungewollter Berechtigung oder unerwarteten Kosten sofort stoppen. Verbindungen sperren, eigene Ressourcen wie unten beschrieben zurückbauen und den Fall melden.

## 1. iPhone und iPad zum ersten Mal bauen

### Simulator und UniFFI

Du brauchst einen Mac mit Apple Silicon, vollständiges Xcode 26 oder neuer samt iOS-26-Simulator, Rust stable gemäß `rust-toolchain.toml` und die Projektabhängigkeiten einschließlich WebRTC 150.0.0. Das Skript unterstützt ausschließlich ARM64. Prüfe mit `xcodebuild -version`, dass das gewünschte Xcode aktiv ist. Ergänze fehlende Targets nur im freigegebenen Bauprofil.

```bash
rustup target add aarch64-apple-ios-sim aarch64-apple-ios
xcrun simctl list devices available
unset WAVEX_SKIP_CORE
CONFIGURATION=Debug bash scripts/ios/build-core.sh iphonesimulator
```

Führe den letzten Befehl vor dem ersten Xcode-Aufruf aus. So kann Xcode die Swift-Datei auch dann beim Einlesen des Projekts finden, wenn sie anfangs fehlt. Das Skript baut `target/ios-core/iphonesimulator/libwavex_mobile.a` und erzeugt daraus die Swift-Bindings, den C-Header und die Moduldatei. Header und Moduldatei liegen unter `include/`. Das Skript aktualisiert außerdem drei Dateien der Arbeitskopie.

- `apps/ios/Wavex/Core/Generated/wavex_core.swift`
- `apps/ios/CoreFFI/wavex_coreFFI.h`
- `apps/ios/CoreFFI/module.modulemap`

Prüfe, dass die Swift-Datei `reviewRequest`, `confirmRequest` und `cloudAgentMachines` enthält. Bei fehlenden Methoden, falscher Architektur oder UniFFI-Prüfsummenfehlern hier anhalten. Nach Änderungen am Rust-Kern die Generierung für die Zielplattform wiederholen. Keine generierten Signaturen von Hand ergänzen.

Ersetze beide Platzhalter durch die IDs aus der Simulatorliste. Das geteilte Scheme heißt **Wavex**. **WavexTests** und **WavexUITests** sind seine Testziele.

```bash
PHONE='<iPhone-Simulator-ID>'
PAD='<iPad-Simulator-ID>'
project=(-project apps/ios/Wavex.xcodeproj -scheme Wavex -configuration Debug)
phone=(-destination "platform=iOS Simulator,id=$PHONE")
xcodebuild "${project[@]}" "${phone[@]}" WAVEX_SKIP_CORE=0 CODE_SIGNING_ALLOWED=NO clean build
xcodebuild "${project[@]}" "${phone[@]}" WAVEX_SKIP_CORE=0 CODE_SIGNING_ALLOWED=NO \
  -only-testing:WavexTests test
xcodebuild "${project[@]}" "${phone[@]}" WAVEX_SKIP_CORE=0 \
  -only-testing:WavexUITests/AgentsFlowTests \
  -only-testing:WavexUITests/TeamFlowTests \
  -only-testing:WavexUITests/VoiceFlowTests test
xcodebuild "${project[@]}" -destination "platform=iOS Simulator,id=$PAD" WAVEX_SKIP_CORE=0 \
  -only-testing:WavexUITests/IPadLayoutTests test
```

Erwarte `BUILD SUCCEEDED` und je Testlauf `TEST SUCCEEDED`. Prüfe im Testbericht die tatsächlichen Fallzahlen einschließlich `RequestPushTests`, `CompactSessionTests`, `AgentBoardTests` und `RemoteVoiceLifecycleTests`. Auf einem iPhone überspringt Xcode die iPad-Klasse. Die ausgewählten UI-Tests arbeiten mit Demos. `LiveStackTests` gehören nicht zu diesem Durchgang.

**Wenn Xcode alten Code sieht** — Öffne `apps/ios/Wavex.xcodeproj`, entferne `WAVEX_SKIP_CORE=1` auch aus den Build-Einstellungen, generiere wie oben neu und wähle **Product → Clean Build Folder**, dann **Run**. Die Phase **Rust core** startet das Skript selbst. Mit gesetztem Schalter und vorhandener Bibliothek endet es vor der Generierung. Clean allein erneuert die Dateien im Repo nicht.

**Simulator in der CI.** Der Job `ios-tests` in `.github/workflows/macos.yml` startet das Skript vor Xcode und erneut in der Phase **Rust core** mit `WAVEX_SKIP_CORE=0`. Bei einem Bau- oder Generierungsfehler sowie fehlenden oder leeren Bindings bricht der Lauf ab. Mit `build-only` baut er nur die App. Sonst laufen auf dem iPhone-Simulator **WavexTests** und **WavexUITests/AgentsFlowTests**. Die UI-Tests verwenden Demo-Daten. Team-, Voice-, iPad- und Live-UI-Tests bleiben separat.

Der Linux-Job `ios-core` vergleicht die drei eingecheckten Dateien mit einer neuen Generierung, auch bei `build-only`, sofern `ios-tests` nicht übersprungen wird. Fehlende oder veraltete Dateien lassen diesen Vergleich scheitern, selbst wenn der Simulator sie für seinen eigenen Lauf neu erzeugt.

### Bedienung ohne Anmeldung

Wähle im Scheme unter **Run → Arguments** die Startargumente `-demo -fast -route agents`. Prüfe **Agents → New agent**, einen Namen, **Create**, dann **Open main chat** und **New task**. Ein leerer Name darf keinen Agent anlegen. Die Demo darf keine kostenpflichtige Cloud-Maschine buchen. Für die Entscheidungsansicht jeweils separat mit `-demo -review-demo agent`, `-demo -review-demo mcp` und zusätzlich mit `-network-offline` starten. Offline darf keine bestätigbare Karte aus dem Cache erscheinen.

**iPad kompakt → breit → kompakt**

1. Öffne kompakt unter **Chats** den Chat X. Wechsle zu **Agents**, öffne über einen Agent den Chat Y und tippe einen ungesendeten Entwurf. Verbreitere das Fenster bis zur geteilten Ansicht. Rechts muss Y mit demselben Entwurf stehen.
2. Verkleinere das Fenster. Zurück führt über den ursprünglichen Agent zur Liste. X ist im anderen Reiter erhalten. Wiederhole mit einem Aufgabenchat und offenem Nebengespräch oder Unteragenten. Breit gehört dessen Ansicht zum richtigen Hauptchat im Inspektor.
3. Wiederhole aus **Chats**. Wähle anschließend im breiten Fenster einen anderen Chat und verkleinere es. Der neue Chat gehört unter **Chats**, die Agent-Seite bleibt erhalten. Aus **Settings** oder einer Agent-Seite ohne offenen Chat darf beim Verbreitern kein verdeckter Chat übernommen werden.

### Echtes iPhone

```bash
unset WAVEX_SKIP_CORE
CONFIGURATION=Debug bash scripts/ios/build-core.sh iphoneos
```

Prüfe die Bibliothek unter `target/ios-core/iphoneos/`. Wähle in Xcode das freigegebene iPhone mit iOS 26 oder neuer und aktivem Entwicklermodus. Prüfe für **Wavex** und **WavexLiveActivity** die zusammengehörigen Test-App-IDs, das Entwicklungsteam und die Entwicklungsprofile. Für die App muss Push mit `aps-environment=development` signiert sein. Keine voreingestellte Team-ID ungeprüft verwenden. Starte zuerst die Demo per **Run**. Für die echte Anmeldung erst die Testziele aus Abschnitt 3 setzen und alle Demo-Argumente entfernen.

## 2. Android zum ersten Mal bauen

Nutze Linux oder macOS mit Bash, JDK 21 als Gradle-JDK, Android SDK und Platform Tools, Rust stable, Python 3 und `rsvg-convert` aus librsvg. `JAVA_HOME` und `ANDROID_HOME` müssen auf die freigegebenen Werkzeuge zeigen. Die Java-Quellkompatibilität 17 ändert die Wahl des Gradle-JDK nicht. Die App hat `minSdk=29` und `compileSdk=targetSdk=37`.

Ergänze nur fehlende Komponenten. Für ein ARM64-Gerät brauchst du `arm64-v8a`, für einen x86-64-Emulator `x86_64`. Die folgenden Befehle bauen beide. Setze zuerst `CARGO_TARGET_DIR` zurück, weil `scripts/android/build-core.sh` den Generator fest unter `target/mobile/uniffi-bindgen` aufruft.

```bash
unset CARGO_TARGET_DIR
sdkmanager --install "platforms;android-37.0" "build-tools;37.0.0" "ndk;29.0.14206865"
export ANDROID_NDK_HOME="${ANDROID_HOME:?}/ndk/29.0.14206865"
rustup target add aarch64-linux-android x86_64-linux-android
cargo install cargo-ndk --locked
export WAVEX_ANDROID_ABIS="arm64-v8a x86_64"
export WAVEX_ANDROID_PROFILE=mobile
cd apps/android
./gradlew --version
./gradlew :app:clean :app:testDebugUnitTest :app:assembleDebug --console=plain --no-configuration-cache
```

- [ ] **Bau** — `preBuild` ruft `:app:buildCore` und `:app:genIcons` auf. `scripts/android/build-core.sh` erzeugt die UniFFI-Dateien in `target/android-core/kotlin/` und je ABI `libwavex_mobile.so` und `libc++_shared.so` unter `target/android-core/jniLibs/`. Prüfe auch das APK `apps/android/app/build/outputs/apk/debug/app-debug.apk` mit dem APK Analyzer. Bei `skipped the .so build` fehlen Voraussetzungen. Kotlin allein genügt nicht. Lasse `-PwavexSkipCore` vollständig weg, auch nach Clean liegen alte Bibliotheken außerhalb des App-Bauordners.
- [ ] **Darstellung** — `scripts/android/gen-icons.sh` und `svg2vd.py` verwenden `assets/icons/`, `apps/android/icons/` und `apps/ios/Wavex/Assets.xcassets/`. Die Schriften kommen aus `apps/ios/Wavex/Fonts/`. Bei `skipped icon rasterization` das Werkzeug bereitstellen und in der Testkopie erneut sauber bauen.
- [ ] **Tests** — Erwarte `BUILD SUCCESSFUL` und ausgeführte JUnit-Fälle, darunter `LoginTargetTest`, `AgentsTest`, `AgentEditsTest`, `MachinesTest`, `TeamTest`, `CloudReplyTest` und `VoiceCallTest`. Prüfe `apps/android/app/build/reports/tests/testDebugUnitTest/index.html`. In `.github/workflows/android.yml` steht `:app:testDebugUnitTest` vor dem Laden des Signierschlüssels und dem Release-Bau. Der Workflow kann veröffentlichen. Für die lokale Prüfung nur die Gradle-Befehle verwenden. Nur im vollständigen Checkout, vom Repo-Stamm aus, kannst du zusätzlich `node --test scripts/tests/android-test-login.test.mjs` ausführen. Dieser Offline-Check prüft Quellverträge ohne Kotlin, Gerät oder Anmeldung.

Nur wenn genau ein freigegebenes, leeres Android-Testgerät oder ein passender Emulator verbunden ist, in `apps/android` fortfahren. Bei weiteren ADB-Zielen vor der Installation stoppen.

```bash
adb devices
adb shell getprop ro.product.cpu.abi
./gradlew :app:installDebug
adb shell am start -n codes.wavex.android/.MainActivity --ez demo true --es route agents
cd ../..
```

Prüfe Agent-Liste, Aufgaben, Werkzeug- und Dateisymbole, Schriften und den Wechsel zwischen Chat und **Agents**. **Android hat in 3.0.0 keinen Push.** Öffne **Agents → Needs you** aktiv und kontrolliere nach einer Entscheidung auf einem anderen Gerät den aktualisierten Zustand.


## 3. Den Testverbund vorbereiten

### Lokal und ohne externe Konten

Falls das lokale Windows-Werkzeug in genau diesem Checkout vollständig vorliegt, kannst du vor der Geräteprüfung zwei isolierte Durchgänge aus dem Repo-Stamm starten. Prüfe zuvor `check.ps1`, `edge.cjs`, `suites.cjs` und `cleanup.cjs` im selben Ordner. Sie benötigen Node, die lokalen Edge-Abhängigkeiten, Git Bash und die vorbereitete Offline-Toolchain mit `target/wavex-tools/withbuild.sh`. Das Werkzeug unter `target/` gehört nicht zwingend zu einer frischen Arbeitskopie. Bei fehlenden Teilen überspringen und als offen notieren.

```powershell
& .\target\wavex-tools\run12\verbund\check.ps1 all
if ($LASTEXITCODE -ne 0) { throw 'Verbundtest fehlgeschlagen' }
& .\target\wavex-tools\run12\verbund\check.ps1 phone
if ($LASTEXITCODE -ne 0) { throw 'Handytest fehlgeschlagen' }
```

Erwarte 13 Fälle für Workspace, Registry und Relay sowie separat einen Rust-Handyfall gegen eine lokale Edge ohne Relay-Schicht. Prüfe Exitcode 0, korrekte Fallzahlen und erfolgreiche Bereinigung. Der Zusatzfall prüft die Nachrichtenzustellung mit leerem Ausgang. Echte Telefone, Weckrufe und eine laufende 2.x-App bleiben separat zu testen.

Für die breitere Prüfung in einer abgeschotteten Bauumgebung mit vorbereiteten Abhängigkeiten jeweils einzeln starten. Auch Tests können Prozesse, lokale Dienste und Dateien erzeugen. Keine echten Zugangsdaten, produktiven Standardeinstellungen oder persönlichen Profile verfügbar machen.

```bash
cargo test --locked -p wavex-client -p wavex-mobile
cargo test --locked --workspace
(cd apps/zgx && cargo test --locked)
(cd edge && npm run test:unit)
(cd edge && npm run test:workerd)
```

Ergebnisse und ignorierte Fälle getrennt erfassen. Bei Fehlern den betroffenen Bereich offen lassen. Ein erfolgreicher Teiltest ersetzt keinen Gesamtlauf.

### Echte Geräte nur mit getrennter Test-Edge und Test-WorkOS

1. **Ziel prüfen.** Verwende eine bereits eingerichtete, kompatible 3.0-Test-Edge mit separaten Datenbeständen und gültigem TLS. Prüfe am freigegebenen Ursprung den Pfad `/health`. Erwarte `ok=true` und `auth=workos`. Prüfe zusätzlich die Zuordnung zum Testprojekt, denn die Antwort allein identifiziert keinen Mandanten. Die Edge benötigt `AUTH_MODE=workos`, `WORKOS_CLIENT_ID` und den geheim hinterlegten `WORKOS_API_KEY` des Testprojekts. Etwaige `WORKOS_ISSUER` und `WORKOS_JWKS_URL` müssen dazu passen. Kein Dev-Bearer für die Rechteabnahme.
2. **Computer A und B.** Nutze vorbereitete Desktop-Testbuilds ohne Cargo-Feature `beta`. Der Beta-Build erzwingt Produktion. Setze in beiden isolierten Startumgebungen `WAVEX_ZGX_EDGE` auf den Testursprung, `WAVEX_ZGX_WORKOS_CLIENT` auf die öffentliche Test-Client-ID und `WAVEX_ZGX_CALLBACK_PORT` auf den jeweils registrierten freien Port. Der lokale Rückruf hat die Form `http://127.0.0.1:<Port>/callback`. Nutze eigene leere `WAVEX_ZGX_ENGINE_DATA` und `WAVEX_ZGX_ENGINE_HOME`, einen freien `WAVEX_ZGX_ENGINE_PORT` und die passende Test-Engine über `WAVEX_ZGX_ENGINE_BIN`. Prüfe die Zielwahl vor dem Anmelden. Die gestartete Engine übernimmt `WAVEX_EDGE_URL` und `WAVEX_WORKOS_CLIENT_ID`. Keine laufende fremde Engine wiederverwenden.
3. **iPhone.** In Xcode unter **Run → Arguments** für Debug `-edge <Test-Edge-Ursprung> -workos <öffentliche-Test-Client-ID>` als Argumente setzen. Der registrierte Rückruf ist `wavex://callback`. Beide Werte werden in der Debug-App gespeichert. Weder fehlende Überschreibungen auf frischen Geräten noch der Wert `prod` sind ein sicherer Testmodus. Vor dem Kaltstart die gespeicherte Testkonfiguration prüfen.
4. **Identitäten.** Für den persönlichen Verbund auf A, B und iPhone dieselbe synthetische Identität Alice in derselben Testorganisation verwenden. Die Erstanmeldung auf A mit Schritt 1 unten verbinden. Für Bob ein separates leeres Testprofil vorsehen. Anmeldung abschließen, Organisation anlegen oder wechseln und abmelden jeweils lokal am betroffenen Gerät. Eine neu angelegte Organisation wird dort sofort ausgewählt. Unter **Settings → Devices** eindeutige Geräte und Erreichbarkeit prüfen. Bei einem zweiten Gerät mit identischer Kennung abbrechen. Die Anmeldung auf A darf keine Anmeldung auf B abschließen und ein lokaler Organisationswechsel darf die anderen Geräte nicht umschalten.
5. **Android ergänzen.** Erst nach Abschnitt 2 und der Prüfung in Punkt 1 ein eigenes leeres Android-Profil mit leerem Browser verwenden. Keine weitere App darf dort `wavex://callback` übernehmen. Diesen Rückruf im Testprojekt registrieren. Ersetze beide Platzhalter durch den freigegebenen HTTPS-Ursprung (DNS-Name in Kleinbuchstaben, ohne Port, Pfad oder abschließenden Schrägstrich) und die öffentliche `client_…`-ID desselben Projekts. Keinen API-Schlüssel übergeben. Die Prüfung beim Bau erkennt Formatfehler, unvollständige Paare und die Produktionswerte. Die tatsächliche Projektzuordnung ist separat zu belegen.

```bash
cd apps/android
testlogin=(-PwavexTestEdge='<HTTPS-Testursprung>' -PwavexTestWorkosClient='<öffentliche-Test-Client-ID>')
./gradlew :app:clean :app:testDebugUnitTest :app:assembleDebug "${testlogin[@]}" --console=plain --no-configuration-cache
cd ../..
```

Prüfe im APK Analyzer die Paket-ID `codes.wavex.android.test<64 Hexzeichen>`. Die Endung ist der SHA-256-Wert über Ursprung, einen Zeilenumbruch (LF) und Client-ID ohne weiteren Umbruch. Jedes Paar erhält eigenen Speicher für Konto, Rückrufstatus, Geräte-ID und Arbeitsdaten. Bei abweichender ID oder vorhandenen Daten stoppen. Ohne beide Optionen verwendet der normale Bau die Standardanmeldung. Die Extras `edge`, `dev-user` und `dev-org` setzen kein Ziel und keine Identität mehr.

Nach erfolgreichem Bau und erneutem `adb devices` mit genau einem freigegebenen Ziel aus dem Repo-Stamm genau das geprüfte APK per `adb install apps/android/app/build/outputs/apk/debug/app-debug.apk` installieren. Über das App-Symbol ohne Startargumente öffnen. Vor Eingabe der Testidentität WorkOS-Ziel und Testprojekt prüfen. Nach dem Rückruf müssen Testorganisation und Geräte-ID stimmen. Prüfe Kaltstart, erneute Verbindung und Abmeldung im selben Profil. Bei unklarem Ziel oder Rückruf bleibt die Anmeldung blockiert. Der native Bau und der Gerätelauf stehen noch aus.

**Optionaler iOS-Rundlauf mit Test-Engine.** Nur mit einem weiteren leeren Simulator, einer eigenen Dev-Edge und der dort angemeldeten Test-Engine für `alice` in `org1` mit `mock` ausführen. Die Klasse setzt `-signedout`, löscht damit gespeicherte Anmeldedaten im Simulator und erstellt ein Bildschirmfoto der Testantwort. Nutze in derselben Bash-Sitzung wie in Abschnitt 1 eine neue Simulator-ID.

```bash
TEST_RUNNER_WAVEX_LIVE_EDGE='<isolierter-Dev-Edge-Ursprung>' \
  xcodebuild "${project[@]}" -destination 'platform=iOS Simulator,id=<leere-Simulator-ID>' \
  WAVEX_SKIP_CORE=0 -only-testing:WavexUITests/LiveStackTests/testSendRoundTripsThroughRealEngine test
```

Erwarte die Testnachricht, eine gestreamte Mock-Antwort und anschließend wieder **Send message**. Fehlt dem Testprozess `WAVEX_LIVE_EDGE`, die Weitergabe an den Test-Runner prüfen und ohne Ersatzadresse abbrechen.

## 4. Die acht Abnahmeschritte

Arbeite die Punkte der Reihe nach ab. Markiere blockierte Punkte einzeln und fahre nur mit unabhängigen Fällen fort. Die Details zu Desktop, Installer, Bühne, Dock und S1 stehen in [Desktop und Installation](desktop-und-installation.md).

| Nr. | Aktion | Erwartetes Ergebnis |
| --- | --- | --- |
| 1 | In einer frisch eingerichteten Testinstallation auf A das Onboarding bis **Start with a team** durchlaufen. **Chief** und zwei weitere Agents auswählen, **Create 3 agents** wählen. B und iPhone verbinden. | Auf der Bühne stehen der Chef und zwei Agents. Die drei erscheinen auch am Handy. Das persönliche Start-Team ist getrennt von den späteren Organisations-Agents. |
| 2 | **Blockiert bis S1 und ein echtes Backend verfügbar sind.** Am iPhone **Agents → New agent**, unter **Runs on** B und unter **Where it works** die Option **In its own sandbox** auswählen. Als `Test-B` erstellen und eine Aufgabe senden. | Unter B erscheint genau eine Sandbox, sie startet und beantwortet die Aufgabe. Demo-Einträge oder lokale Prozesse belegen das nicht. |
| 3 | Den Chef per **Call** bitten, die Aufgabe an den Agent auf B zu verteilen und vor Abschluss eine Rückfrage zu stellen. Am iPhone antworten. | Die Marke fliegt auf der Bühne, **Board** zeigt die Aufgabe. Die Rückfrage erscheint unter **Needs you** und im aktivierten Dock. Genau eine Antwort erreicht den richtigen Aufgabenchat. |
| 4 | B in den Ruhezustand versetzen. Nach dem Offline-Status am Handy einmal `B-01` an den auf B laufenden Agent senden. B wieder wecken und verbinden. | Die Nachricht wartet und wird genau einmal auf B verarbeitet. A übernimmt die Ausführung nicht. Der Verlauf stimmt auf allen Geräten überein. |
| 5 | **Blockiert bis S1 und ein echtes Backend verfügbar sind.** In einem dafür freigegebenen Fehlerfall nur die entbehrliche Test-VM während eines laufenden Zugs beenden. | Der Zug wird nachvollziehbar fortgesetzt oder klar als fehlgeschlagen gemeldet. Kein dauerhaftes Hängen und keine doppelte Wirkung. |
| 6 | Alice und Bob in getrennten Chats desselben Team-Agents nach dem synthetischen SharePoint-Dokument X suchen lassen. Das Team-Gedächtnis kontrollieren. | Alice findet X. Bob erhält weder X noch dessen private Kennung, Auszüge oder Links. Das Team-Gedächtnis enthält nichts daraus. |
| 7 | Bei Bobs geöffnetem Team-Chat dessen Nutzungsrecht am Desktop entziehen. | Die offene Verbindung schließt sofort. Kein weiteres Lesen, Senden oder erneutes Verbinden mit dem alten Recht. Alice bleibt arbeitsfähig. |
| 8 | Einen freigegebenen 2.x-Testclient mit eigenem leerem Profil an dasselbe Testkonto anschließen. Einen gewöhnlichen Chat abwechselnd in 2.x und 3.0.0 verwenden und beide neu starten. | Alte Chats und neue Nachrichten bleiben lesbar, korrekt geordnet und ohne Duplikate. Fehlende Funktionen erscheinen nicht als defekte Bedienfelder. Die 3.0-Agentdaten bleiben erhalten. |

### Durchführbare Variante ohne S1

Führe nach Schritt 1 am iPhone **Agents → New agent → Runs on → B → Where it works → On the computer → Create** mit dem Namen `Test-B` aus. Öffne **Open main chat**, kehre zum Agent zurück und wähle **New task**. Lass dir ein Testwort zurückgeben. Prüfe in Schritt 3 und 4 genau diesen Agent. Für Schritt 5 kannst du separat die Verbindung von B während einer Antwort unterbrechen und wiederherstellen. Prüfe auf doppelte Antworten, sichtbare Fehler und Wiederanschluss. Ein Netzabbruch ist kein VM-Abbruch.

Die optionale private Cloud aus Abschnitt 7 lässt sich getrennt prüfen. Dort verwaltet B die Zuordnung, die Aufgabe läuft auf der Cloud-Maschine. Der Schlaf von B ist deshalb kein Test für den Schlaf der Cloud-Maschine. Die vollständige Sandbox-Abnahme bleibt in beiden Varianten offen.

**Gemischte Geräte.** Wiederhole einen normalen Chat in beiden Richtungen mit iPhone und Computer, gegebenenfalls zusätzlich mit dem geprüften Android-Testbau aus Abschnitt 3. Prüfe nach kurzer Netztrennung Entwurf, Reihenfolge, Empfang und Zähler. Der ältere Client muss nachweislich auf den Testmandanten begrenzt sein. Fehlt diese Möglichkeit, bleibt Schritt 8 blockiert. `-no-relay-layer` in iOS-Debug simuliert nur die fehlende Relay-Schicht. Die WorkOS-Test-Edge muss ältere Server- oder Team-Geräte-Tokens ohne Einschreibezeit ablehnen. Prüfe zuerst die Token-Erneuerung mit der bestehenden Testregistrierung. Fehlt die Einschreibezeit auch im Gerätedatensatz, bleibt der Test bis zu einer autorisierten Neuregistrierung blockiert.


## 5. Voice und Anträge am echten iPhone

### Den Chef und einen Agent anrufen

- [ ] Auf einem freigegebenen, erreichbaren Voice-Host Codex mit dem ChatGPT-Testzugang anmelden. Prüfe Nutzungsbudget, Mikrofonfreigabe am iPhone und die Fähigkeiten `voice-client-media-v1` und `voice-target-v1`. Unter **Settings → Voice → Codex runs on** den Testhost wählen. Der Reiter **Voice** kann sofort einen Anruf starten. Das Startargument `-remote-voice` oder `WAVEX_REMOTE_VOICE=1` blendet den Einstieg auch ohne geeigneten Host ein. Ein fehlender Login oder veralteter Host muss erkennbar sein. Bei fehlender Freigabe für Realtime bleibt der echte Anruf offen.
- [ ] **Agents → Chief → Call** öffnen. Sage „Gib Test-B die Aufgabe, für B-01 eine Farbe zu wählen. Frag mich zuerst nach Blau oder Grün.“ Prüfe das tatsächliche Ziel, die Übergabe aus Schritt 3 und die Zuordnung der Antwort. Stummschalten, wieder einschalten, auflegen und direkt **Test-B → Call** starten. Der zweite Anruf muss zum gewählten Agent führen. Nach dem Auflegen darf kein Gespräch weiterlaufen. Läuft Codex auf A und der angesprochene Agent auf B, prüfe die Zuordnung mit einer nur auf B vorbereiteten Testmarke. Die Relaisverbindung auf A darf keine eigenen Werkzeuge ausführen. Bei einem Team-Agent ist kein Anruf vorgesehen.
- [ ] Für die Zähler einen offenen Agent-Antrag erzeugen. Am Desktop müssen **Agents** in der Seitenleiste und **Needs you** den Antrag mitzählen. Die Agent-Karten zählen weiterhin Chats. Eine normale Rückfrage im Chat und ein formeller Änderungsantrag haben unterschiedliche Bedienwege.

### APNs und ausdrückliche Entscheidungen

An der Test-Edge müssen `APNS_KEY_P8` als Geheimnis sowie `APNS_KEY_ID`, `APNS_TEAM_ID` und `APNS_TOPIC` zum Testprojekt und zur signierten App passen. Keine voreingestellten Werte übernehmen. Prüfe bei der Registrierung die Umgebung `sandbox`. Kann die App das eingebettete Entwicklungsprofil nicht erkennen, fällt sie auf `production` zurück. Dann stoppen. Nach der ersten Sitzung Mitteilungen erlauben und **Settings → Notifications** in Wavex eingeschaltet lassen. Der Simulator ersetzt diese Prüfung nicht.

Bitte den Chief auf einem persönlichen Computer, einen privaten Computer-Agent mit eindeutigem Testnamen vorzuschlagen. Prüfe auch einen vorbereiteten, harmlosen MCP-Antrag ohne Geheimnisse, etwa das Abschalten eines Testservers. Keine fremden Programme installieren oder starten. Für jeden Fall einen **neuen** Antrag erzeugen. Die Edge meldet eine neue Antragszeile nur einmal, höchstens vier pro Stapel und zwölf pro zehn Minuten und Raum. Der Push enthält die Referenz. Die vollständigen Angaben liefert der Computer, auf dem der Antrag wartet.

| Fall | Vorgehen und Soll |
| --- | --- |
| Warm | App im Hintergrund lassen. Über **View** öffnen. Der richtige Antrag erscheint ohne Entscheidung. Im Vordergrund unterdrückt die App Banner, dort **Agents → Needs you** prüfen. |
| Zustimmung | Mitteilung erweitern, **Approve** wählen. Gerät, Antragsteller, Ziel und Änderung lesen. Bei MCP auch vollständige Adresse und Authentifizierungsart oder Programm mit Argumenten prüfen. Erst **Confirm approval** darf die Änderung einmal ausführen. |
| Kalt und Ablehnung | Eine bereits zugestellte Mitteilung bei beendetem App-Prozess öffnen. **Decline** führt zur Prüfung. Zuerst **Close** wählen, der Antrag bleibt offen. Bei einem weiteren Kaltstart mit neuem Antrag **Confirm decline** wählen. Die Änderung unterbleibt und der Antrag verschwindet nach Abgleich auf den anderen Geräten. |
| Gesperrt | **Approve** und **Decline** separat am gesperrten Gerät wählen. Ohne Geräteauthentifizierung darf keine Entscheidung erfolgen. Auch nach erfolgreichem Entsperren ist die Bestätigung in der App nötig. |
| Offline | Nach Zustellung das iPhone vom Netz trennen, danach separat den haltenden Computer offline nehmen. Keine Freigabe aus der gespeicherten Karte. Nach Wiederverbindung **Check again** wählen und den aktuellen Stand erneut lesen. |
| Verändert oder erledigt | Nach Öffnen der Prüfung auf A den betroffenen Test-Agent ändern oder auf B den Antrag bereits beantworten. Dann die alte Ansicht bestätigen. Kein zweiter Effekt, kein Überschreiben. Bei fehlender Verifikation muss die App neu prüfen oder auf den haltenden Computer verweisen. |
| Abgemeldet oder gewechselt | Mit offener Prüfung lokal abmelden oder das Testkonto wechseln. Die alte Mitteilung darf keinen Inhalt freigeben und keine Entscheidung ins neue Konto mitnehmen. Danach neu anmelden und den ursprünglichen Stand prüfen. |

Kontrolliere auf dem haltenden Computer die tatsächliche Wirkung und bei zwei parallelen Anträgen das richtige Abräumen. Eine Aktion darf nur den zugehörigen Agent- oder MCP-Antrag treffen. Nach der ersten Bestätigung ist die Prüfung verbraucht. Auf einem aktuellen Halter mit `request-review-v1` wird die Revision abgeglichen. Ohne diese Fähigkeit darfst du über die Mitteilung nur dem Anlegen eines Agents oder dem Abschalten eines eindeutig identifizierten MCP-Servers zustimmen. Bei einem Löschantrag für einen Cloud-Agent darf die Mitteilung keine Zustimmung anbieten. Fehlende Ausführungsdetails niemals durch blindes Bestätigen umgehen. Wenn der Rechner die Aktion nicht bestätigt, den Zustand dort klären, bevor du es erneut versuchst.

## 6. SharePoint, Outlook und Entzug im Team

**Voraussetzungen für Schritte 6 und 7**

- [ ] Nur synthetische Nutzer Alice und Bob in einer isolierten WorkOS-Organisation und einem eigenen Microsoft-Testmandanten verwenden. Vertrag, Kontenlimit, Datenregion, Weitergabe an Composio und Kosten vorher freigeben. Ein lokaler Test mit Attrappen belegt keinen echten Microsoft-Zugriff.
- [ ] Das separate Composio-Testprojekt hat seinen eigenen `COMPOSIO_API_KEY` ausschließlich im Secret-Speicher der Test-Edge. `COMPOSIO_API_URL` bezeichnet den Backend-Ursprung und wählt allein kein Testprojekt. Bei eigenen OAuth-Konfigurationen ordnet `COMPOSIO_AUTH_CONFIGS` als JSON-Objekt die App-IDs `sharepoint` und `outlook` den jeweiligen Test-Konfigurations-IDs zu. Das SharePoint-Toolkit heißt `share_point`. Der Rückweg `/integrations/connected` verwendet `CLOUD_EDGE_URL` oder sonst den Ursprung der Anfrage. Beide müssen auf erlaubte Testziele zeigen. Keine Geheimnisse in Argumenten, Screenshots oder Logs.
- [ ] Ein dediziertes, leeres Team-Gerät mit gültiger Testregistrierung und den passenden Runner-Schlüsseln der Test-Edge steht bereit. Der Warnhinweis vor Einrichtung und in der Verwaltung muss verständlich sein. Ohne Sandbox können Agents lokale Dateien anderer Mitglieder und Geräteschlüssel lesen. Deshalb nur gegenseitig vertrauende Testpersonen und ausschließlich **Codex** oder **Muse**. Keine Team-Cloud. Bei fehlendem Vertrauen den gesamten Teamversuch auslassen.

### Mit zwei Identitäten prüfen

1. **Kontrollprobe.** Bereite ein lesbares gemeinsames Dokument und das allein für Alice lesbare X mit einem zufälligen Prüfwort im Inhalt vor. Lege zusätzlich einen nur für Alice sichtbaren Kalendereintrag und einen gemeinsamen Vergleichstermin an. Prüfe die Rechte direkt im Testmandanten. Bob muss das gemeinsame Dokument sehen können. Ein leerer oder defekter Zugang ist kein Beweis für Isolation.
2. **Rechte.** Am Desktop einen Team-Agent mit SharePoint einrichten. Unter **Who may use it** für **Everyone in the team** zunächst **No access** und für Alice und Bob einzeln **Use** setzen. **See** erlaubt nur Ansicht. **Manage** erlaubt Verwaltung. Auch ein Admin benötigt das Nutzungsrecht für einen eigenen Chat und darf keine fremden Mitglieder-Chats lesen.
3. **Zustimmung.** Beide verbinden unter **Settings → Integrations** jeweils ihr eigenes SharePoint-Testkonto. Auf dem Handy unter **Agents → Teamname → Agent → Start a chat** getrennte Chats öffnen. Ohne **May read my connected accounts** ist Lesen gesperrt. Je Mitglied nur die angezeigte App erlauben und die Abfrage im eigenen Chat neu senden. Ein vom Agent gestarteter Unterchat oder eine Routine darf diesen Zugriff nicht übernehmen.
4. **SharePoint.** Alice sucht X und gibt das Prüfwort zurück. Bob sucht mit demselben Agent nach X, ohne das Prüfwort im Auftrag zu sehen. Bob findet das gemeinsame Dokument, erhält aber keinerlei private Treffer. Prüfe zusätzlich Team-Gedächtnis, neue Chats, Suche und Vorschauen. Das Prüfwort darf dort für Bob nirgends auftauchen. Keine privaten Inhalte ins Team-Gedächtnis kopieren.
5. **Outlook-Kalender getrennt.** Outlook erst jetzt hinzufügen und pro Nutzer separat verbinden. Die frühere Zustimmung zu SharePoint reicht nicht. Erst nach **Allow** für Outlook im jeweiligen Mitgliederchat nach Terminen im Testzeitraum fragen. Beide finden den Vergleichstermin, nur Alice sieht ihren privaten Termin. Fehlt ein lesendes Kalenderwerkzeug, bleibt der Kalenderfall offen. Ein Mail-Treffer genügt nicht.
6. **Schreiben und Widerruf.** Prüfe mit einem ausschließlich synthetischen Testobjekt den Wunsch nach einer Terminänderung. Der Team-Agent darf ausschließlich lesen. Ein Schreibversuch muss ohne Änderung scheitern, auch bei vorliegender Lesezustimmung. Keine Einladung oder Nachricht versenden. Nimm die Zustimmung zurück und prüfe mit einer neuen, noch unbekannten Testinformation, dass weitere Abfragen gesperrt sind.
7. **Offene Verbindung.** Bob lässt seinen Chat auf dem iPhone geöffnet. Setze am Desktop sein Recht von **Use** auf **See**, danach auf **No access**. Prüfe, dass keine Gruppenfreigabe weiter **Use** gewährt. Die Verbindung muss sofort schließen, der Inhalt verschwinden und der nächste Sendeversuch scheitern. Bei **See** darf der Agent noch sichtbar sein. Nach Neustart und nach Wiederverbindung eines zuvor offline geschalteten Testgeräts dürfen Verlauf und Zugriff nicht zurückkehren. Eine endgültige Ablehnung `no_right` darf keine endlose Wiederholung auslösen.

## 7. Private Cloud und Zugriff auf Computer

**Kostenpflichtiger Zusatzlauf.** Vorher eine getrennte Test-Cloud, ein festes Zeit- und Guthabenlimit, eine verantwortliche Person für den Rückbau und den Ausgangsbestand vereinbaren. Nur bereits freigegebenes Testguthaben verwenden. Keine Abos, Käufe oder Zahlungsdaten. Bei fehlendem Inventar oder fehlender Löschmöglichkeit keine Maschine starten.

- [ ] Die Test-Edge hat `CLOUD_ACCESS` nur für die vorgesehenen Test-IDs, `CLOUD_ACCOUNTS`, `CLOUD_PROVISION`, `CLOUD_WAKE`, `CLOUD_SLEEP`, `CLOUD_DELETE`, einen freigegebenen `SANDBOX_PROVIDER` sowie passende `RUNNER_JWT_PRIVATE_KEY` und `RUNNER_JWT_PUBLIC_KEY`. `CLOUD_EDGE_URL`, Vault, Maschinenabbild und etwaige Downloadquellen müssen zum Testsystem gehören. Ein Cloud-Anbieter ist kein Nachweis für S1.
- [ ] Prüfe `CLOUD_MAX_AWAKE`, `CLOUD_MAX_SESSIONS`, `CLOUD_IDLE_MINUTES`, verfügbare Credits und den angezeigten Tarif. Die persönliche Cloud muss eingeschaltet sein, die Edge `agentSessions=true` melden und der erreichbare Heimcomputer `cloud-agents-v1` unterstützen. Bei fehlender Fähigkeit oder fehlendem Modell keine Anlage erzwingen.

### Eine Maschine je privatem Agent

1. Am iPhone **Agents → New agent**, B unter **Runs on**, **In the cloud** unter **Where it works** und ein angebotenes Modell wählen. Kein Repository nötig. Bei **Create a Cloud agent?** zunächst abbrechen. Es darf keine neue Maschine entstehen. Erst nach Kontrolle des Tarifs mit **Create agent** bestätigen. Die Maschine startet sofort und verbraucht im Wachzustand Credits.
2. Prüfe genau eine Zuordnung von Agent zu Maschine unter **Settings → Devices** und am Agent. Hauptchat und Aufgabe sollen dasselbe synthetische Arbeitsdokument auf dieser Maschine sehen. B verwaltet die Zuordnung und darf keinen Ersatzlauf starten. Verbundene Apps und Zugriffe auf A, B oder deren Chats bleiben gesperrt. Prüfe das mit einem dafür angelegten Testchat und einer harmlosen Testmarke.
3. **Doppelbuchung verhindern.** Bei unklarer Antwort den Editor offen lassen. Erst Gerätebaum, Agent-Liste und Cloud-Inventar abgleichen. Nur im selben offenen Editor bleibt die Erstellungs-ID für die Wiederholung erhalten. Nach Schließen oder Neustart keinen zweiten Agent gleichen Namens auf Verdacht anlegen. Prüfe nach einem freigegebenen Wiederholungsfall genau eine Maschine und einen Verbrauchsverlauf. Bei abweichender Zuordnung sofort stoppen.
4. Bei **Awake** am Desktop unter **Routines** eine freigegebene einmalige Test-Routine für einen späteren Zeitpunkt einrichten. Vor dem Termin **Sleep** wählen und **Asleep** abwarten. Die Maschine muss über den Termin hinaus schlafen. Erst dann **Wake** manuell prüfen. Die Routine kann beim Aufwachen einmal nachgeholt werden. Diesen Modellaufruf vorab einplanen und die Routine nach dem Wiederverbinden entfernen. **Archive** behält die Maschine und legt sie schlafen. **Bring back** darf keine zweite buchen. Bei nicht erreichbarem Heimcomputer die Verwaltung aussetzen.
5. **Datenablauf.** Die Aufbewahrung im Schlaf hängt vom Anbieter ab. Falls vorhanden, `expiresAt` prüfen. Nur entbehrliche Daten verwenden. Für den Ablauf eine vorbereitete Testmaschine im Zustand `data_expired` nehmen. Kein automatischer Neuaufbau durch Öffnen, Routine oder normales Wiederholen. Bei **Machine error** versucht **Retry** einen gewöhnlichen Neustart. Bei **Files expired** öffnet dieselbe Schaltfläche am iPhone den Dialog für einen Neuanfang. **Set up machine** betrifft fehlende Zuordnung, **Start fresh** ersetzt die abgelaufene Maschine unwiderruflich durch eine leere und kann erneut kosten. Zunächst abbrechen und Bestand prüfen. Nur mit gesonderter Freigabe ersetzen. Eine inzwischen geänderte Maschinen-ID muss die alte Bestätigung unwirksam machen.

### Persönliche Cloud-Projektchats separat prüfen

Verwende nur ein freigegebenes synthetisches Testrepository. Zwei neue persönliche Cloud-Projektchats müssen jeweils unter **Reaches → Isolated** beginnen. Auch eine alte kontoweite Einstellung oder eine alte Gerätefreigabe ohne nachgewiesene Bestätigung für genau diesen Chat genügt nicht. Bei einem Altchat zuerst Isolation prüfen. Gerätezugriff erfordert eine neue Einzelbestätigung. Ein isolierter Projektchat darf weiterhin seinen eigenen delegierten Cloud-Unterchat erreichen.

Nur wenn ausdrücklich erlaubt, im Ortsmenü des ersten Chats **Reaches → All devices** wählen. Das gestattet Befehle und Schreiben in Chats auf den Computern. Prüfe ausschließlich eine vereinbarte harmlose Testmarke im leeren Zielchat. Der zweite Chat, ein neuer Entwurf und private Cloud-Agents dürfen diese Berechtigung nicht erben. Stelle den ersten Chat wieder auf **Isolated** und prüfe, dass weitere Zugriffe verweigert werden. Bei fehlendem Menü auf einer alten Edge keine Freigabe unterstellen.

## 8. Rückbau und Abschluss

- [ ] Zuerst Gespräche beenden, Routinen entfernen, Gerätezugriffe auf **Isolated** setzen und kostenpflichtige Maschinen schlafen legen. Testbestand mit dem vorab erfassten Bestand vergleichen. Agent- und Projektmaschinen getrennt prüfen, bei Bedarf über die autorisierte Testverwaltung für `/cloud/{org}/agent-sessions` und `/cloud/{org}/sessions`.
- [ ] Nur die eindeutig diesem Lauf zugeordneten, entbehrlichen Maschinen löschen. Bei privaten Agents **Delete → Delete agent** verwenden. Das löscht die Maschinendateien dauerhaft. Projektmaschinen separat in der Testverwaltung entfernen. Warten, bis die Löschung bei Edge und Anbieter abgeschlossen ist und keine weitere Belastung entsteht. Schlafen, Archivieren und Schließen der App genügen nicht.
- [ ] **Achtung bei `scripts/cloud-dev.sh`** — Das Skript ist kein Einstieg in diesen Verbund. `MODE=local` nutzt Testprozesse. `MODE=boat` kann mit `BOAT_API_KEY` echte Kosten und einen externen Tunnel erzeugen. Beim Beenden löscht es **keine Maschinen**. Die Restliste ist kein Eigentumsnachweis. Nur eigene Testmaschinen manuell löschen, möglichst vor Ende des Zugangs. Bei unvollständiger Liste oder unklarer Eigentümerschaft den Cloud-Verantwortlichen sofort einschalten und die Kostenkontrolle offen halten.
- [ ] Team-Zustimmungen und Rechte zurücknehmen, beide Composio-Verbindungen je Testperson trennen, OAuth-Freigaben im Testmandanten widerrufen und eigene Testobjekte entfernen. Test-Geräteregistrierungen, Runner und Push-Ziele zurücknehmen. Lokal auf jedem Gerät abmelden. Testschlüssel nach dem vereinbarten Verfahren sperren. Isolierte Profile, gespeicherte Debug-Ziele und Testkopien über die Testverwaltung entfernen.
- [ ] Dokumentiere verbleibende Ressourcen, Kostenstand und alle offenen Fälle. Ohne echte APNs-, Voice-, Rechte- und Versionsprüfung sowie die beiden S1-Fälle gibt es nur eine Teilabnahme.

### Zum Nachschlagen im Checkout

- [iOS-Projekt](../../apps/ios/README.md), [Rust und Swift](../../scripts/ios/build-core.sh), [Scheme](../../apps/ios/Wavex.xcodeproj/xcshareddata/xcschemes/Wavex.xcscheme), [iPad-Stapel](../../apps/ios/WavexTests/CompactSessionTests.swift), [Push-Aktionen](../../apps/ios/Wavex/App/PushNotifications.swift) und [erneute Prüfung](../../crates/client/src/agents.rs)
- [Android-App](../../apps/android/app/build.gradle.kts), [Rust und Kotlin](../../scripts/android/build-core.sh), [Startparameter](../../apps/android/app/src/main/java/codes/wavex/android/MainActivity.kt) und [WorkOS-Client](../../crates/client/src/auth.rs)
- [Desktop-Zielwahl](../../apps/zgx/src/auth.rs), [Edge-Konfiguration](../../edge/src/env.ts), [Antragsgrenzen](../../edge/src/request-pushes.ts), [Team-Zustimmung](../../edge/src/integrations/team.ts), [Integrationsrechte](../../edge/src/integrations/routes.ts), [Cloud-Zustände](../../edge/src/cloud/cloud-account.ts) und [Rückbau im Testskript](../../scripts/cloud-dev.sh)
