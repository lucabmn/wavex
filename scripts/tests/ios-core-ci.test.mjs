// The Xcode Cloud hook, simulator preparation and Rust core phase run with local doubles.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import test from 'node:test';

const source = path => readFileSync(new URL('../../' + path, import.meta.url), 'utf8').replaceAll('\r\n', '\n');
const job = source('.github/workflows/macos.yml').split('\n  ios-tests:\n')[1].split(/\n  \w/)[0];
const steps = job.split(/^      - /m);
const prepare = steps.find(step => step.startsWith('name: Build the Rust core for the simulator'));
const script = 'scripts/ios/build-core.sh';
const out = 'target/ios-core/iphonesimulator';
const bindings = {
    'wavex_core.swift': ['apps/ios/Wavex/Core/Generated/wavex_core.swift'],
    'wavex_coreFFI.h': ['apps/ios/CoreFFI/wavex_coreFFI.h', out + '/include/wavex_coreFFI.h'],
    'wavex_coreFFI.modulemap': ['apps/ios/CoreFFI/module.modulemap', out + '/include/module.modulemap'],
};

function fixture(t, stale) {
    const parent = realpathSync(tmpdir());
    const dir = mkdtempSync(join(parent, 'ios core '));
    t.after(() => {
        assert.equal(realpathSync(dir), dir);
        assert.equal(dirname(dir), parent);
        rmSync(dir, { recursive: true });
    });
    function write(path, data) {
        mkdirSync(dirname(join(dir, path)), { recursive: true });
        writeFileSync(join(dir, path), data, { mode: 0o755 });
    }
    write(script, source(script));
    if (stale) {
        write(out + '/libwavex_mobile.a', 'old');
        for (const [file, paths] of Object.entries(bindings)) {
            for (const path of [...paths, out + '/gen/' + file]) write(path, 'old');
        }
    }
    write('tools/cargo', `#!/bin/bash
set -eu
if [[ "$1" == "--version" ]]; then exit 0; fi
if [[ "$1" == "metadata" ]]; then echo "$0" > cargo-for-bindgen; exit 0; fi
[[ "$*" == "build --locked -p wavex-mobile "* ]]
case " $* " in
    *" --lib "*)
        [[ ! -e fail-core ]] || exit 41
        [[ "$*" == *"--target aarch64-apple-ios-sim" ]]
        profile=debug
        if [[ "$*" == *"--profile mobile "* ]]; then profile=mobile; fi
        dir=target/aarch64-apple-ios-sim/$profile
        mkdir -p "$dir"
        cp revision "$dir/libwavex_mobile.a" ;;
    *" --bin uniffi-bindgen --features bindgen --profile mobile "*)
        [[ ! -e fail-bindgen ]] || exit 44
        mkdir -p target/mobile
        cp tools/generate target/mobile/uniffi-bindgen ;;
    *) exit 42 ;;
esac
`);
    write('tools/generate', `#!/bin/bash
set -eu
cargo metadata
[[ "$1 $2" == "generate --library" && "$4 $5 $6" == "--language swift --out-dir" ]]
[[ "$3" == "$PWD/target/aarch64-apple-ios-sim/mobile/libwavex_mobile.a" ]]
printf '%s' "\${8-}" > generator-option
[[ ! -e fail-generate ]] || exit 43
mkdir -p "$7"
for file in wavex_core.swift wavex_coreFFI.h wavex_coreFFI.modulemap; do
    if [[ -e omit-$file ]]; then continue; fi
    if [[ -e empty-$file ]]; then : > "$7/$file"; continue; fi
    printf '%s %s' "$(cat "$3")" "$file" > "$7/$file"
done
`);
    function run(command, revision) {
        write('revision', revision);
        const result = spawnSync(process.env.TEST_BASH || 'bash', ['--noprofile', '--norc', '-ec', `
            export HOME="$PWD" PATH="$PWD/tools:/usr/bin:/bin" WAVEX_SKIP_CORE=1
            [[ "$(command -v cargo)" == "$PWD/tools/cargo" ]]
            ${command}
        `], { cwd: dir, encoding: 'utf8', env: { ...process.env, BASH_ENV: '', CARGO_HOME: '', RUSTUP_HOME: '' } });
        assert.ifError(result.error);
        return result;
    }
    const read = path => readFileSync(join(dir, path), 'utf8');
    function check(revision) {
        assert.equal(read(out + '/libwavex_mobile.a'), revision);
        for (const [file, paths] of Object.entries(bindings)) {
            for (const path of paths) assert.equal(read(path), revision + ' ' + file, path);
        }
    }
    return { write, read, run, check };
}

const phase = 'CONFIGURATION=Debug PLATFORM_NAME=iphonesimulator WAVEX_SKIP_CORE=0 bash ' + script;
test('iOS build script disables optional Swift formatting', t => {
    const { run, read } = fixture(t, false);
    const result = run(phase, 'new');
    assert.equal(result.status, 0, result.stderr);
    assert.equal(read('generator-option'), '--no-format');
});

test('Linux ios-core compares all three unformatted UniFFI outputs', () => {
    const core = source('.github/workflows/macos.yml').split('\n  ios-core:\n')[1].split(/\n  \w/)[0];
    const lines = core.replaceAll('\\\n', '').split('\n').map(line => line.trim());
    const generate = lines.find(line => line.startsWith('target/debug/uniffi-bindgen generate '));
    assert.match(generate, / --language swift --out-dir "\$RUNNER_TEMP\/gen" --no-format >\/dev\/null$/);
    assert.deepEqual(lines.filter(line => line.startsWith('diff ')), Object.entries(bindings).map(
        ([file, [path]]) => `diff -u ${path} "$RUNNER_TEMP/gen/${file}"`));
});

for (const stale of [true, false]) {
    test(`simulator prepares ${stale ? 'stale' : 'missing'} bindings before Xcode discovers sources`, t => {
        const { run, check } = fixture(t, stale);
        const command = prepare.split('run: |\n')[1];
        const first = run(command, 'before-xcode');
        assert.equal(first.status, 0, first.stderr);
        check('before-xcode');
        const second = run(phase, 'in-xcode');
        assert.equal(second.status, 0, second.stderr);
        check('in-xcode');
    });
}

const failures = [
    ['fail-core', 41], ['fail-bindgen', 44], ['fail-generate', 43],
    ...Object.keys(bindings).map(file => ['omit-' + file, 1]),
    ['empty-wavex_core.swift', 1],
];
for (const [fault, status] of failures) {
    test(`Rust core phase stops with stale files present on ${fault}`, t => {
        const { read, run, write } = fixture(t, true);
        write(fault, '');
        const result = run(phase, 'new');
        assert.equal(result.status, status, result.stderr);
        assert.equal(read(out + '/libwavex_mobile.a'), 'old');
        for (const path of Object.values(bindings).flat()) assert.equal(read(path), 'old', path);
    });
}

test('both simulator paths refresh the core and only the test path runs the two offline suites', () => {
    const [tests, build] = steps.filter(step => step.includes('xcodebuild -project Wavex.xcodeproj'));
    assert.match(job, /inputs\.ios && !contains\(fromJSON\(inputs\.skip\), 'ios-tests'\)/);
    assert.match(job, /key: \$\{\{ inputs.pass-key \}\}-ios-tests/);
    assert.ok(steps.indexOf(prepare) < steps.indexOf(tests) && steps.indexOf(prepare) < steps.indexOf(build));
    assert.doesNotMatch(prepare, /\bif:|continue-on-error|\|\|/);
    assert.match(prepare, /WAVEX_SKIP_CORE=0 bash scripts\/ios\/build-core\.sh iphonesimulator/);
    assert.doesNotMatch(job, /WAVEX_SKIP_CORE[:=]\s*1|cp apps\/ios\/CoreFFI|LiveStack/);
    for (const step of [tests, build]) {
        assert.doesNotMatch(step, /continue-on-error|\|\|/);
        assert.match(step, /WAVEX_SKIP_CORE=0/);
        assert.match(step, /platform=iOS Simulator,id=\$IOS_SIMULATOR_ID/);
    }
    assert.match(tests, /if: \$\{\{ !inputs.build-only \}\}/);
    assert.match(tests, /\btest\s*$/);
    assert.deepEqual(tests.match(/-only-testing:\S+/g), ['-only-testing:WavexTests', '-only-testing:WavexUITests/AgentsFlowTests']);
    assert.match(build, /if: inputs.build-only\n/);
    assert.match(build, /\bbuild\s*$/);
    assert.doesNotMatch(build, /-only-testing|\btest\b/);
});

const postClone = 'apps/ios/ci_scripts/ci_post_clone.sh';

test('Xcode Cloud prepares both targets and the next shell finds Cargo without a login profile', t => {
    const { run, write, read, check } = fixture(t, false);
    write(postClone, source(postClone));
    write('tools/curl', `#!/bin/sh
set -eu
while [ "$1" != "--output" ]; do shift; done
cp "$HOME/tools/installer" "$2"
`);
    write('tools/installer', `#!/bin/sh
set -eu
mkdir -p "$HOME/.cargo/bin"
cp "$HOME/tools/fake-rustup" "$HOME/.cargo/bin/rustup"
cp "$HOME/tools/cargo" "$HOME/.cargo/bin/cargo"
`);
    write('tools/fake-rustup', `#!/bin/sh
echo "$*" >> "$HOME/commands"
`);
    const hook = run('cd apps/ios/ci_scripts && ./ci_post_clone.sh', 'prepare');
    assert.equal(hook.status, 0, hook.stderr);
    assert.match(read('commands'), /toolchain install stable .*--target aarch64-apple-ios,aarch64-apple-ios-sim/);
    const build = run('export PATH=/usr/bin:/bin\n' + phase, 'cloud');
    assert.equal(build.status, 0, build.stderr);
    check('cloud');
    assert.match(read('cargo-for-bindgen').trim(), /\/\.cargo\/bin\/cargo$/);
});

test('Xcode Cloud stops when the Rust installer cannot be downloaded', t => {
    const { run, write } = fixture(t, false);
    write(postClone, source(postClone));
    write('tools/curl', '#!/bin/sh\nexit 22\n');
    const result = run('cd apps/ios/ci_scripts && ./ci_post_clone.sh', 'offline');
    assert.equal(result.status, 22, result.stderr);
});
