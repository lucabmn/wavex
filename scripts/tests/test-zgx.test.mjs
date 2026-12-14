// Run the actual CI entry point against a tiny checkout and a local zgx double.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, dirname, join } from 'node:path';
import test from 'node:test';

const source = String.raw`local KEY = "screens/shell/sidebar.luau::"
local expected = "screens/shell/sidebar.luau::open"
app:set_state(KEY .. "open", true)
expect(app:state('ds/box.luau::a/b')).to_be("ds/box.luau::a/b")
app:set_state("ds/box.luau::open", "assets/my/file")
expect(app:state("app.luau::open")).to_be(true)
`;
const native = source.replace('screens/shell/sidebar', 'screens\\\\shell\\\\sidebar')
    .replace("state('ds/box", "state('ds\\\\box").replace('set_state("ds/box', 'set_state("ds\\\\box');

function run(t, platform, output, status, program = 'absolute', known = '') {
    const parent = realpathSync(tmpdir());
    const dir = mkdtempSync(join(parent, 'zgx test '));
    const original = lstatSync(dir, { bigint: true });
    t.after(() => {
        const current = lstatSync(dir, { bigint: true });
        assert.ok(current.isDirectory() && current.ino === original.ino && current.dev === original.dev);
        assert.equal(realpathSync(dir), dir);
        assert.equal(dirname(dir), parent);
        assert.match(basename(dir), /^zgx test [a-zA-Z0-9]{6}$/);
        rmSync(dir, { recursive: true });
    });
    const write = (file, data) => writeFileSync(join(dir, file), data, { mode: 0o755 });
    const read = file => readFileSync(join(dir, file), 'utf8');
    for (const path of ['apps/zgx/ui/tests', 'scripts/ci', 'tools', 'scratch']) mkdirSync(join(dir, path), { recursive: true });
    for (const name of ['test-zgx.sh', 'zgx-windows-ui.mjs']) {
        write('scripts/ci/' + name, readFileSync(new URL('../ci/' + name, import.meta.url), 'utf8').replaceAll('\r\n', '\n'));
    }
    write('scripts/ci/zgx-known-failures.txt', known);
    write('apps/zgx/ui/tests/demo.test.luau', source);
    write('apps/zgx/ui/main.luau', source);
    write('tools/uname', '#!/usr/bin/env bash\necho "$PLATFORM"\n');
    if (program === 'replaced') {
        // Simulate a different directory at the same path after the test program ran.
        write('tools/stat', '#!/usr/bin/env bash\nif [[ -f "$BASE/observed" ]]; then echo 1:9; else echo 1:4; fi\n');
        write('tools/rm', '#!/usr/bin/env bash\ntouch "$BASE/unexpected-rm"\n');
    }
    write('tools/zgx', `#!/usr/bin/env bash
set -eu
[[ "$#" == 2 && "$1" == test ]]
cp "$2/tests/demo.test.luau" "$BASE/observed"
cmp "$2/main.luau" "$BASE/apps/zgx/ui/main.luau"
printf '%s\\n' "$OUTPUT"
exit "$STATUS"
`);
    const result = spawnSync(process.env.TEST_BASH || 'bash', ['--noprofile', '--norc', '-c', `
export BASE="$PWD" TMPDIR="$PWD/scratch" PATH="$PWD/tools:$PATH"
case "$PROGRAM" in
    absolute|replaced) set -- "$PWD/tools/zgx" ;;
    relative) set -- ./tools/zgx ;;
    default) set -- ;;
esac
bash scripts/ci/test-zgx.sh ui "$@"
`], { cwd: dir, encoding: 'utf8', env: { ...process.env, PLATFORM: platform, PROGRAM: program, OUTPUT: output, STATUS: String(status) } });
    assert.ifError(result.error);
    assert.equal(read('apps/zgx/ui/tests/demo.test.luau'), source);
    assert.ok(existsSync(join(dir, 'observed')), result.stderr);
    assert.equal(read('observed'), platform === 'Linux' ? source : native);
    if (program === 'replaced') {
        assert.equal(existsSync(join(dir, 'unexpected-rm')), false);
        assert.equal(readdirSync(join(dir, 'scratch')).length, 1);
    } else {
        assert.deepEqual(readdirSync(join(dir, 'scratch')), []);
    }
    return result;
}

for (const program of ['absolute', 'relative', 'default']) {
    test(`Git Bash adapts only test state modules with executable lookup by ${program} path`, t => {
        const result = run(t, 'MINGW64_NT', 'ok   demo (2 ms)', 0, program);
        assert.equal(result.status, 0, result.stderr);
        assert.match(result.stdout, /1 tests, 0 failed/);
    });
}

test('Unix runs the original UI tests', t => {
    assert.equal(run(t, 'Linux', 'ok   demo (2 ms)', 0).status, 0);
});

test('Windows rejects a new failure, a runner error and an empty run', t => {
    for (const [output, status] of [['FAIL demo (demo.test.luau)', 1], ['ok   demo (2 ms)', 2], ['no tests', 0]]) {
        assert.equal(run(t, 'MSYS_NT', output, status).status, 1);
    }
});

test('a known failure cannot hide an unparsed FAIL line', t => {
    const output = 'FAIL demo (demo.test.luau)\nFAIL extra (tests/other (1).test.luau)';
    assert.equal(run(t, 'MINGW64_NT', output, 1, 'default', 'luau: demo\n').status, 1);
});

for (const platform of ['MINGW64_NT', 'Linux']) {
    test(`a known failure cannot hide an unrelated runner error on ${platform}`, t => {
        for (const status of [1, 7]) {
            const result = run(t, platform, 'FAIL demo (demo.test.luau)', status, 'default', 'luau: demo\n');
            assert.equal(result.status, status === 1 ? 0 : 1);
        }
    });
}

test('cleanup leaves a replaced scratch directory alone', t => {
    const result = run(t, 'MINGW64_NT', 'ok   demo (2 ms)', 0, 'replaced');
    assert.notEqual(result.status, 0);
    assert.match(result.stderr, /refusing to remove/);
});
