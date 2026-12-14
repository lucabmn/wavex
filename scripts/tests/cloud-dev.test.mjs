// Only run an LF copy in a synthetic checkout. No .dev.vars, network or real signals.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, dirname, join } from 'node:path';
import test from 'node:test';

const source = readFileSync(new URL('../cloud-dev.sh', import.meta.url), 'utf8').replaceAll('\r\n', '\n');
const bash = process.env.TEST_BASH || 'bash';

function removeFixture(parent, root, original) {
    const current = lstatSync(root, { bigint: true });
    assert.ok(current.isDirectory() && current.ino === original.ino && current.dev === original.dev);
    assert.equal(realpathSync(root), root);
    assert.equal(dirname(root), parent);
    assert.match(basename(root), /^wavex-cloud-test-[a-zA-Z0-9]{6}$/);
    rmSync(root, { recursive: true, maxRetries: 10, retryDelay: 100 });
}

function run(t, { guest: overrides, ...options } = {}) {
    const parent = realpathSync(tmpdir());
    const root = mkdtempSync(join(parent, 'wavex-cloud-test-'));
    const original = lstatSync(root, { bigint: true });
    t.after(() => removeFixture(parent, root, original));
    const write = (name, data) => writeFileSync(join(root, name), data, { mode: 0o755 });
    const read = name => existsSync(join(root, name)) ? readFileSync(join(root, name), 'utf8') : '';
    const stub = (name, body) => write(name, '#!/usr/bin/env bash\nset -eu\n' + body + '\n');
    for (const dir of ['scripts', 'tools', 'apps/zgx/ui', 'edge/node_modules/.bin', 'target/debug', 'target/cloud-dev/debug']) {
        mkdirSync(join(root, dir), { recursive: true });
    }
    write('scripts/cloud-dev.sh', source);
    if (options.USED) {
        mkdirSync(join(root, 'state/gui/data'), { recursive: true });
        write('state/gui/data/session.json', 'untouched');
    }
    stub('tools/uname', 'echo "$PLATFORM"');
    stub('tools/date', 'echo 12345');
    stub('tools/mktemp', `[[ "$*" == "-d /tmp/wavex-cloud-dev.XXXXXXXX" ]]
mkdir -m 700 "$BASE/state"
echo "$BASE/state"`);
    stub('tools/openssl', 'echo synthetic');
    stub('tools/grep', 'case "$*" in *.dev.vars*) [[ -z "$NO_KEY" ]]; exit ;; esac\nexec /usr/bin/grep "$@"');
    stub('tools/sleep', 'exec /usr/bin/sleep 0.06');
    stub('tools/node', 'exec "$NODE" "$@"');
    stub('tools/lsof', `[[ "$*" == *"-a -p "*":27861"* && -f "$BASE/host" || "$*" == *":27900"* ]]`);
    stub('tools/cargo', `echo "$*" >> "$BASE/builds"
[[ "$*" != *wavex-zgx* || -z "$FAIL_BUILD" ]]`);
    for (const name of ['python3', 'pkill', 'cloudflared']) stub('tools/' + name, 'echo "$0" >> "$BASE/unexpected"; exit 1');
    const hold = `echo "$$" >> "$BASE/children"
for ((i=0;i<60;i++)); do [[ ! -e "$BASE/stop-$$" ]] || exit 0; /usr/bin/sleep 0.45; done`;
    const wrangler = `BASE="$(cd .. && pwd)"
echo "$*" >> "$BASE/wrangler"
env > "$BASE/edge-env"
while (( $# )); do
    if [[ "$1" == --env-file ]]; then
        [[ "$2" -ef "$BASE/state/edge.env" && -f "$2" && ! -s "$2" ]] || exit 1
        echo "$2" > "$BASE/edge-env-file"
    fi
    shift
done
${hold}`;
    stub('edge/node_modules/.bin/wrangler', wrangler);
    stub('tools/npx', 'echo "$*" >> "$BASE/wrangler"');
    stub('tools/curl', `case "$*" in
    *127.0.0.1:27699/health*) echo "{\\"ok\\":true,\\"auth\\":\\"$AUTH\\"}" ;;
    *127.0.0.1:27699/dev/cloud/fake-sandboxes*)
        [[ "$*" == *"Authorization: Bearer user_cd12345@org_clouddev"* ]]
        if [[ -n "$NO_FAKE" ]]; then echo '{}'; else cat "$BASE/snapshot"; fi ;;
    *) echo unexpected >> "$BASE/unexpected"; exit 1 ;;
esac`);
    const env = {
        WAVEX_CLOUD_ACCOUNT: 'cloud-account', WAVEX_EDGE_URL: 'http://127.0.0.1:27699',
        WAVEX_DEVICE_NAME: 'Cloud session', WAVEX_DEVICE_PLATFORM: 'cloud',
        WAVEX_IPC_PORT: '27754', WAVEX_DATA_DIR: '/wrong', WAVEX_EDGE_TOKEN: 'wrong'
    };
    const guest = (id, fields) => ({ id, state: 'ready', env: { ...env, ...fields, ...overrides } });
    write('snapshot-template', JSON.stringify({ sandboxes: [
        guest('fk_12345678', {
            WAVEX_CLOUD_AGENT: 'writer',
            WAVEX_RUNNER_ENROLL: 'org_clouddev.user_cd12345.cloud-agent-00000000-0000-4000-8000-000000000001.code'
        }),
        guest('fk_12345679', {
            WAVEX_CLOUD_CHAT: 'project', WAVEX_CLOUD_BRANCH: 'main', WAVEX_CLOUD_REPO: 'https://example.invalid/a/repo',
            WAVEX_CLOUD_PATH: 'PROJECT_ROOT/repo',
            WAVEX_RUNNER_ENROLL: 'org_clouddev.user_cd12345.cloud-00000000-0000-4000-8000-000000000002.code'
        })
    ] }));
    const app = `BASE="$(cd "$(dirname "$0")" && cd ../../.. && pwd)"
case "$0" in
    */wavex-zgx) role=ui ;;
    *) role=host; [[ -z "\${WAVEX_CLOUD_AGENT:-}" ]] || role=agent; [[ -z "\${WAVEX_CLOUD_CHAT:-}" ]] || role=project ;;
esac
{ echo "args=$*"; env; } > "$BASE/$role"
if [[ "$role" == ui ]]; then
    mkdir -p "$BASE/state/sessions/stale"
    echo 987654 > "$BASE/state/sessions/stale/pid"
    for ((i=0;i<60;i++)); do
        [[ ! -e "$BASE/stop-$$" && ( ! -e "$BASE/agent" || ! -e "$BASE/project" ) ]] || exit 0
        /usr/bin/sleep 0.1
    done
    exit 2
fi
if [[ "$role" == host ]]; then
    [[ ! -e "$BASE/fail-host" ]] || exit 2
    mkdir -p "$WAVEX_DATA_DIR"; echo synthetic > "$WAVEX_DATA_DIR/ipc-token"
fi
${hold}`;
    stub('target/debug/wavex', 'echo "args=$*" > "$BASE/host"; exit 1');
    stub('target/cloud-dev/debug/wavex', app);
    stub('target/cloud-dev/debug/wavex-zgx', app);
    if (options.FAIL_HOST) write('fail-host', '');
    const result = spawnSync(bash, ['--noprofile', '--norc', '-c', `
export BASE=$PWD STATE=$PWD/state HOME=$PWD/user PATH="$PWD/tools:/usr/bin:/bin"
sed "s|PROJECT_ROOT|$STATE/projects|g" snapshot-template > snapshot
# Exercise the default mktemp branch if the system temp path contains spaces.
if [[ ! "$STATE" =~ ^/[A-Za-z0-9._/-]+$ && ! -d "$STATE" ]]; then unset STATE; fi
kill() {
    [[ $# == 3 && "$1" =~ ^-(TERM|KILL)$ && "$2" == -- && "$3" =~ ^-[1-9][0-9]*$ ]] || {
        echo unexpected >> "$BASE/unexpected"; return 1
    }
    local pid="\${!#}"; pid="\${pid#-}"
    echo "$pid" >> "$BASE/stopped"; : > "$BASE/stop-$pid"
}
source scripts/cloud-dev.sh
`, 'scripts/cloud-dev.sh'], { cwd: root, encoding: 'utf8', timeout: 45000, env: {
        SystemRoot: process.env.SystemRoot || '', NODE: process.execPath, USER: 'test', MODE: 'local',
        PLATFORM: 'Linux', NO_KEY: '', NO_FAKE: '',
        MSYS2_ARG_CONV_EXCL: '*', AUTH: 'dev', FAIL_BUILD: '', WAVEX_ZGX_ENV: 'production',
        WAVEX_ZGX_ENGINE_PRODUCTION: '1', WAVEX_WORKOS_CLIENT_ID: 'wrong', WAVEX_IPC_TOKEN: 'wrong',
        WAVEX_RUNNER_ENROLL: 'wrong', WAVEX_ZGX_ENGINE_BIN: '/wrong', CODEX_HOME: '/wrong',
        CLOUDFLARE_API_TOKEN: 'wrong', BOAT_API_KEY: 'wrong', WAVEX_EDGE_TOKEN: 'wrong', ...options
    } });
    if (result.error) t.diagnostic(result.stderr);
    assert.ifError(result.error);
    assert.equal(read('unexpected'), '');
    const profile = name => Object.fromEntries(read(name).split(/\r?\n/).map(line => line.split(/=(.*)/)));
    return { ...result, read, profile };
}

test('cleanup refuses a different directory identity', t => {
    const parent = realpathSync(tmpdir());
    const root = mkdtempSync(join(parent, 'wavex-cloud-test-'));
    const original = lstatSync(root, { bigint: true });
    t.after(() => removeFixture(parent, root, original));
    assert.throws(() => removeFixture(parent, root, { dev: original.dev, ino: original.ino + 1n }), assert.AssertionError);
    assert.ok(existsSync(root));
});

test('a separate headless dev engine and non-beta ZGX share only the test profile and IPC endpoint', t => {
    const { status, stdout, stderr, read, profile } = run(t);
    const host = profile('host'), ui = profile('ui');
    assert.equal(host.args, 'headless', stderr);
    assert.equal(ui.args, 'main');
    assert.equal(status, 0, stderr);
    assert.match(stdout, /\] opening wavex-zgx main$/m);
    assert.match(read('builds'), /--no-default-features.*--bin wavex-zgx/);
    assert.doesNotMatch(read('builds'), /beta/);
    assert.match(read('wrangler'), /--ip 127\.0\.0\.1.*AUTH_MODE:dev.*SANDBOX_PROVIDER:fake.*BOAT_API_KEY:/);
    assert.match(read('wrangler'), /--persist-to .*state/);
    assert.equal(read('edge-env-file').trim(), profile('edge-env').HOME.replace(/edge-home$/, 'edge.env'));
    assert.match(profile('edge-env').HOME, /\/state\/edge-home$/);
    assert.doesNotMatch(read('edge-env'), /wrong|production/);
    assert.equal(host.WAVEX_EDGE_TOKEN, 'user_cd12345@org_clouddev');
    assert.equal(host.WAVEX_ORG_ID, 'org_clouddev');
    assert.equal(host.WAVEX_EDGE_URL, 'http://127.0.0.1:27699');
    assert.equal(host.WAVEX_WORKOS_CLIENT_ID, '');
    assert.equal(host.WAVEX_WORKOS_API_BASE, host.WAVEX_EDGE_URL);
    assert.equal(host.WAVEX_IPC_PORT, '27861');
    assert.match(host.HOME, /\/state\/gui\/home$/);
    assert.equal(ui.HOME, host.HOME);
    assert.equal(ui.WAVEX_ZGX_ENGINE_HOME, host.HOME);
    assert.equal(ui.WAVEX_ZGX_ENGINE_DATA, host.WAVEX_DATA_DIR);
    assert.equal(ui.WAVEX_ZGX_ENGINE_PORT, host.WAVEX_IPC_PORT);
    assert.equal(ui.WAVEX_ZGX_EDGE, host.WAVEX_EDGE_URL);
    assert.equal(ui.WAVEX_RELEASES_URL, host.WAVEX_EDGE_URL + '/releases');
    assert.equal(ui.WAVEX_ZGX_ENGINE_SPAWN, '0');
    assert.equal(ui.WAVEX_ZGX_NO_BROWSER, '1');
    assert.equal(ui.WAVEX_ZGX_CALLBACK_PORT, '27862');
    assert.equal(ui.WAVEX_ZGX_WORKOS_CLIENT, 'cloud-dev');
    assert.equal(ui.WAVEX_EDGE_TOKEN, undefined);
    assert.doesNotMatch(read('ui') + read('host'), /wrong|production|WAVEX_ZGX_ENGINE_PRODUCTION=1/);
});

test('agent and project guests use separate homes, data, enrollment and free ports, cleanup ignores stale PID files', t => {
    const { status, stderr, profile, read } = run(t);
    assert.equal(status, 0, stderr);
    const agent = profile('agent'), project = profile('project');
    assert.equal(agent.WAVEX_CLOUD_AGENT, 'writer');
    assert.equal(project.WAVEX_CLOUD_CHAT, 'project');
    assert.match(project.WAVEX_CLOUD_PATH, /\/state\/projects\/repo$/);
    assert.equal(project.WAVEX_CLOUD_BRANCH, 'main');
    assert.equal(agent.WAVEX_CLOUD_CHAT, undefined);
    assert.equal(project.WAVEX_CLOUD_AGENT, undefined);
    for (const [i, child] of [agent, project].entries()) {
        assert.equal(child.args, 'headless');
        assert.equal(child.WAVEX_EDGE_URL, 'http://127.0.0.1:27699');
        assert.equal(child.WAVEX_EDGE_TOKEN, undefined);
        assert.match(child.WAVEX_RUNNER_ENROLL, /^org_clouddev\.user_cd12345\.cloud-/);
        assert.equal(child.WAVEX_IPC_PORT, String(27901 + i));
        assert.ok(child.HOME.endsWith('/sessions/fk_' + (12345678 + i) + '/home'));
        assert.equal(child.WAVEX_DATA_DIR, child.HOME.replace(/home$/, 'data'));
    }
    const ids = name => read(name).trim().split(/\s+/).sort();
    assert.equal(ids('children').length, 4);
    assert.deepEqual([...new Set(ids('stopped'))], ids('children'));
});

for (const options of [{ GUI_PORT: '27754' }, { EDGE_PORT: '0' }, { SESSION_PORT_BASE: '65536' },
    { GUI_PORT: '27862' }, { GUI_PORT: '27900' }, { USED: 'yes' }, { MODE: 'other' },
    { CALLBACK_PORT: '27741' }, { NO_KEY: 'yes' }, { PLATFORM: 'MINGW64_NT' }, { MODE: 'boat' }]) {
    test('rejects unsafe settings before building ' + JSON.stringify(options), t => {
        const { status, read } = run(t, options);
        assert.notEqual(status, 0);
        assert.equal(read('builds'), '');
        assert.equal(read('wrangler'), '');
        if (options.USED) assert.equal(read('state/gui/data/session.json'), 'untouched');
    });
}

for (const options of [{ FAIL_BUILD: 'yes' }, { AUTH: 'workos' }, { FAIL_HOST: 'yes' }, { NO_FAKE: 'yes' }]) {
    test('no fallback window on failure ' + JSON.stringify(options), t => {
        const { status, read } = run(t, options);
        assert.notEqual(status, 0);
        assert.equal(read('ui'), '');
        if (options.FAIL_BUILD) assert.equal(read('wrangler'), '');
        if (options.AUTH || options.NO_FAKE) assert.equal(read('host'), '');
    });
}

for (const guest of [{ WAVEX_EDGE_URL: 'https://example.invalid' }, { WAVEX_RUNNER_ENROLL: '' }]) {
    test('rejects unsafe guest settings ' + JSON.stringify(guest), t => {
        const { status, stderr, read } = run(t, { guest });
        assert.notEqual(status, 0);
        assert.match(stderr, /cannot verify the local fake sandbox list/);
        assert.equal(read('agent') + read('project'), '');
    });
}
