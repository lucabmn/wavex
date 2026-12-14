#!/usr/bin/env node
// Offline source contracts and synthetic fixtures. Kotlin runs in :app:testDebugUnitTest.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import test from 'node:test';

const read = path => readFileSync(new URL('../../' + path, import.meta.url), 'utf8').replaceAll('\r\n', '\n');
const app = 'apps/android/app/';
const src = app + 'src/main/java/codes/wavex/android/';
const gradle = read(app + 'build.gradle.kts');
const model = read(src + 'core/AppModel.kt');
const rust = read('crates/client/src/auth.rs');
const constant = name => rust.match(new RegExp('pub const ' + name + ': &str = "([^"]+)"'))[1];
const production = constant('PRODUCTION_EDGE_URL');
const original = constant('WORKOS_CLIENT_ID');
const edge = 'https://lab.example.test';
const client = 'client_01J00000000000000000000000';
const login = () => read(src + 'core/LoginTarget.kt');

test('only debug sets the pair, neither an intent nor a callback picks the destination', () => {
    const main = read(src + 'MainActivity.kt');
    assert.doesNotMatch(main, /getString\("(edge|dev-user|dev-org|workos|client_id)"\)|getQueryParameter/);
    assert.doesNotMatch(model, /launch\.edge|options\.dev/);
    assert.match(main, /data\.scheme != "wavex"[\s\S]+data\.host == "callback"/);
    assert.match(main, /demo = extras\?\.getBoolean\("demo"\)/);
    const debug = gradle.slice(gradle.indexOf('        debug {'), gradle.indexOf('        release {'));
    for (const property of ['wavexTestEdge', 'wavexTestWorkosClient']) {
        assert.ok(debug.includes('gradleProperty("' + property + '")'));
        assert.equal(gradle.split(property).length, 2);
    }
    assert.match(debug, /edge != null \|\| client != null/);
    for (const [field, variable] of [['TEST_EDGE', 'edge'], ['TEST_WORKOS_CLIENT', 'client']]) {
        const declaration = 'buildConfigField("String", "' + field + '", ';
        assert.ok(gradle.slice(0, gradle.indexOf('    buildTypes {')).includes(declaration + '"\\"\\"")'));
        assert.ok(debug.includes(declaration + '"\\"$' + variable + '\\"")'));
    }
    assert.doesNotMatch(gradle.slice(gradle.indexOf('        release {')), /TEST_EDGE|TEST_WORKOS_CLIENT|applicationIdSuffix/);
});

test('exercise the actual Gradle allowlists with synthetic build properties', () => {
    function pattern(name) {
        const match = gradle.match(new RegExp('val ' + name + ' = Regex\\("""(.+?)"""\\)'));
        assert.ok(match, name);
        return new RegExp('^(?:' + match[1] + ')(?![\\s\\S])');
    }
    const origin = pattern('testEdgePattern');
    const id = pattern('testClientPattern');
    assert.ok(origin.test(edge) && id.test(client));
    for (const bad of ['', 'http://lab.example.test', edge + '/', edge + '?x', edge + '#x',
        edge + ':443', edge + '.', edge + '\n', edge + '\\x', edge + '"', 'https://a@lab.example.test',
        'https://-lab.example.test', 'https://a..test', 'https://127.0.0.1', 'https://%65dge.wavex.codes',
        'https://EDGE.WAVEX.CODES', 'https://' + 'a'.repeat(64) + '.test']) assert.ok(!origin.test(bad), bad);
    for (const bad of ['', 'sk_example', 'client_', client + '\n', client + '"', client + '&state=other',
        client.slice(1), client.toLowerCase(), client + '0']) assert.ok(!id.test(bad), bad);
    assert.ok(gradle.includes('edge != "' + production + '"'));
    assert.ok(gradle.includes('client != "' + original + '"'));
    assert.match(gradle, /testEdgePattern\.matches\(edge\)/);
    assert.match(gradle, /testClientPattern\.matches\(client\)/);
});

test('each public pair has a separate app sandbox before credentials are read', () => {
    const hash = (a, b) => createHash('sha256').update(a + '\n' + b).digest('hex');
    const fixture = read(app + 'src/test/java/codes/wavex/android/core/LoginTargetTest.kt');
    assert.ok(fixture.includes('.test' + hash(edge, client)));
    assert.notEqual(hash(edge, client), hash(edge, original));
    assert.notEqual(hash(edge, client), hash(production, client));
    for (const source of [gradle, login()]) {
        assert.ok(source.includes('MessageDigest.getInstance("SHA-256")'));
        assert.ok(source.includes('"$edge\\n$client"'));
    }
    assert.match(gradle, /applicationIdSuffix = "\.test\$digest"/);
    assert.match(login(), /require\(debug/);
    assert.match(login(), /packageName == "codes\.wavex\.android\.test\$digest"/);
    assert.match(model, /LoginTarget\.forBuild\([\s\S]*BuildConfig\.DEBUG, app\.packageName,[\s\S]*BuildConfig\.TEST_EDGE, BuildConfig\.TEST_WORKOS_CLIENT,[\s\S]*CredentialStore\(app\)/);
    assert.ok(read(app + 'src/main/AndroidManifest.xml').includes('android:allowBackup="false"'));
});

test('the Rust authorize template permits a byte-preserving client substitution', () => {
    const ffi = read('crates/mobile/src/client_ffi/mod.rs');
    assert.ok(ffi.includes('zc::auth::workos_authorize_url(&state)'));
    const format = rust.match(/pub fn workos_authorize_url[\s\S]+?format!\(\s*"([^"]+)"/)[1];
    const state = 's t&1+' + original;
    const values = [original, constant('CALLBACK_SCHEME') + '://callback', state];
    const url = format.replace('{WORKOS_API_BASE}', constant('WORKOS_API_BASE'))
        .replaceAll('{}', () => encodeURIComponent(values.shift()));
    const changed = url.replace('&client_id=' + original + '&', '&client_id=' + client + '&');
    const parsed = new URL(changed);
    assert.equal(parsed.origin + parsed.pathname, 'https://api.workos.com/user_management/authorize');
    assert.deepEqual([...parsed.searchParams], [['response_type', 'code'], ['client_id', client],
        ['redirect_uri', 'wavex://callback'], ['provider', 'authkit'], ['state', state]]);
    const target = login();
    assert.ok(target.includes('query[index] != "client_id=' + original + '"'));
    assert.ok(target.includes('query[index] = "client_id=$client"'));
    assert.ok(target.includes('val client = testClient ?: return coreUrl'));
    assert.match(model, /loginTarget\.authorizeUrl\(workosAuthorizeUrl\(state\)\)/);
    assert.match(model, /if \(url == null\) \{\s*authState = null[\s\S]*?return null\s*\}\s*authState = state/);
    assert.ok(read(src + 'ui/SignInScreen.kt').includes('model.beginSignIn() ?: return@Button'));
    assert.match(model, /cb\.state != authState[\s\S]+authState = null[\s\S]+signIn\(cb\.code\)/);
});

test('exchange, refresh, profile lookup and CoreConfig share a fixed origin', () => {
    assert.match(model, /val edgeUrl[\s\S]{0,20}loginTarget\.edgeUrl/);
    assert.match(model, /CoreConfig\(\s*edgeUrl = edgeUrl,/);
    assert.equal(model.match(/authListOrgs\(edgeUrl,/g)?.length, 2);
    assert.ok(model.includes('authExchangeCode(edgeUrl, code)'));
    assert.ok(model.includes('authRefresh(edgeUrl, exchange.tokens.refreshToken, org.organizationId)'));
});

test('only debuggable builds read automation extras, and demo wins over a reset', () => {
    const main = read(src + 'MainActivity.kt');
    assert.ok(!main.includes('extras?.getBoolean("signedout")'), 'unfiltered signedout extra');
    assert.ok(main.includes('applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0'));
    assert.match(main, /model\.boot\(\s*launchOptions\(\s*debuggable = debuggable,/);
    const policy = read(src + 'core/LaunchPolicy.kt');
    assert.doesNotMatch(main + policy, /"(edge|dev-user|dev-org|workos|client_id)"/);
    const release = policy.split('if (!debuggable) {')[1]?.split('\n    }')[0];
    assert.equal(release?.trim(), 'return if (demo) LaunchOptions(demo = true, route = text("route")) else LaunchOptions()');
    assert.ok(policy.includes('signedOut = reset && !offline'));
    assert.ok(policy.includes('val offline = demo || reset && route != null'));
});

test('boot leaves a running client untouched and never clears the demo account', () => {
    const boot = model.slice(model.indexOf('fun boot('), model.indexOf('fun demoOptions()'));
    assert.ok(boot.includes('if (_client.value != null) return\n        launch = options'), 'launch changed before guard');
    assert.ok(boot.includes('if (options.signedOut && !options.demo) {\n            cancelSignIn()\n            credentials.clear()'));
    assert.equal(boot.match(/credentials\.clear\(\)/g)?.length, 1);
    const main = read(src + 'MainActivity.kt');
    assert.equal(main.match(/handleCallback\(intent\)/g)?.length, 2);
    assert.ok(main.includes('else model.browser.links.tryEmit(data)'));
    assert.ok(main.includes('if (model.voice.live) model.voice.requestStage()'));
});

test('demo actions end with the demo, while deliberate sign-out still forgets the real account', () => {
    const leave = model.slice(model.indexOf('fun signOut()'), model.indexOf('val accountName:'));
    assert.ok(leave.includes('fun signOut() = signOutLocally(forget = true)'));
    assert.match(leave, /if \(!wasDemo\) \{\s*credentials\.clear\(\)\s*if \(forget\) coreDir\.deleteRecursively\(\)/);
    assert.ok(leave.includes('if (wasDemo) launch = LaunchOptions()'));
    assert.ok(read(src + 'ui/SettingsScreen.kt').includes('model.signOut()'));
});

test('all demo entries isolate drafts even if setup fails after publishing the client', () => {
    const demo = model.slice(model.indexOf('fun startDemo()'), model.indexOf('private val edgeUrl'));
    assert.ok(model.includes('options.demo || options.route != null && stored == null -> startDemo()'));
    assert.ok(model.includes('private val persistsNewSession get() = !launch.demo'));
    assert.match(demo, /if \(_client\.value != null\) return\s*launch = launch\.copy\(demo = true\)/);
    assert.ok(demo.includes('start(Credentials.Demo(demoOptions()))'));
    assert.match(demo, /if \(_client\.value == null\) \{\s*launch = LaunchOptions\(\)\s*\} else \{\s*lastDraft = NewSessionDraft\(\)/);
    assert.ok(model.includes('newSessionImages = emptyList()\n        if (wasDemo) launch = LaunchOptions()'));
});

test('offline demo never fetches a missing profile from a stored account', () => {
    const start = model.slice(model.indexOf('private fun start(credentials:'), model.indexOf('fun startDemo()'));
    assert.ok(start.includes('if (!demo) backfillProfile()'));
    assert.ok(model.includes('val stored = if (options.demo) null else credentials.stored()'));
    assert.ok(model.includes('options.demo || options.route != null && stored == null'));
});

test('only a current profile response may write the organization and refresh the workspace', () => {
    const lookup = model.slice(model.indexOf('private fun backfillProfile()'), model.indexOf('fun signOut()'));
    const [before, after] = lookup.split('authListOrgs(edgeUrl, stored.tokens.accessToken)');
    assert.match(before, /val client = _client\.value \?: return\s+val stored = credentials\.stored\(\) as\? Credentials\.WorkOs \?: return[\s\S]+scope\.launch/);
    assert.ok(after.includes('orgs.firstOrNull { it.organizationId == stored.orgId } ?: return@launch'));
    const guard = 'if (!canBackfillProfile(client, _client.value, stored, credentials.stored(), profile.orgName)) return@launch';
    const apply = 'credentials.profile = profile.copy(orgName = org.name) refreshWorkspace()';
    assert.ok(after.replace(/\s+/g, ' ').includes('val profile = credentials.profile ' + guard + ' ' + apply));
    assert.equal(lookup.match(/credentials\.profile =/g)?.length, 1);
    assert.equal(lookup.match(/refreshWorkspace\(\)/g)?.length, 1);
});

test('profile backfill checks client identity and account membership independently of token rotation', () => {
    const policy = read(src + 'core/ProfileBackfill.kt').split('): Boolean =')[1];
    assert.deepEqual(policy.trim().split(/\s*&&\s*/), [
        'client === currentClient',
        'current is Credentials.WorkOs',
        'current.userId == stored.userId',
        'current.orgId == stored.orgId',
        'orgName == null',
    ]);
});

test('all demo entry points abandon browser callbacks and in-flight exchanges', () => {
    const start = model.slice(model.indexOf('private fun start(credentials:'), model.indexOf('fun startDemo()'));
    assert.ok(start.includes('if (demo) cancelSignIn()'));
    assert.ok(model.includes('fun handleCallback(url: String) {\n        if (isDemo) return'));
    const cancel = model.split('private fun cancelSignIn() {')[1]?.split('\n    }')[0];
    for (const action of ['authState = null', 'signInJob?.cancel()', 'orgChoice.value = null']) {
        assert.ok(cancel?.includes(action), action);
    }
    assert.ok(model.includes('signInJob = scope.launch { signIn(cb.code) }'));
    assert.ok(model.includes('catch (e: CancellationException) {\n            throw e'));
});

test('welcome sync and summary routes never present the saved account as the demo identity', () => {
    const onboarding = read(src + 'ui/OnboardingScreen.kt');
    const sync = onboarding.slice(onboarding.indexOf('private fun syncStatus('), onboarding.indexOf('private fun SyncPage('));
    assert.ok(sync.includes('if (model.isDemo) return model.accountDetail'));
    assert.ok(sync.indexOf('model.credentials.profile.email') > sync.indexOf('if (model.isDemo)'));
    assert.equal(onboarding.match(/model\.credentials\.profile/g)?.length, 1);
    assert.ok(onboarding.includes('syncStatus(model, "You\'re signed in")'));
    assert.ok(onboarding.includes('add("Sync" to syncStatus(model, "Signed in"))'));
});

test('a malformed debug property must not affect release configuration or produce a usable APK', () => {
    const debug = gradle.slice(gradle.indexOf('        debug {'), gradle.indexOf('        release {'));
    assert.doesNotMatch(debug, /require\(|check\(/);
    assert.match(debug, /name == "preDebugBuild"[\s\S]*doFirst \{\s*throw GradleException/);
    assert.match(debug, /applicationIdSuffix = "\.invalid"/);
    assert.ok(login().includes('require(packageName == "codes.wavex.android")'));
});

test('local debug JVM tests precede release secrets and have no login properties', () => {
    const workflow = read('.github/workflows/android.yml');
    const beforeKey = workflow.slice(workflow.indexOf('build tools ('), workflow.indexOf('      - id: signing'));
    assert.match(beforeKey, /working-directory: apps\/android\n        run: \.\/gradlew :app:testDebugUnitTest --console=plain --no-configuration-cache\n/);
    assert.doesNotMatch(beforeKey, /wavexTest|WORKOS|secrets\./);
    assert.equal(workflow.match(/:app:testDebugUnitTest/g)?.length, 1);
});
