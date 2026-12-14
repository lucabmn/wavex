// Run with node --test scripts/tests/desktop-packaging.test.mjs.
// Run only isolated decisions with synthetic inputs. Never run either installer.
import { readFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import assert from 'node:assert/strict';
import test from 'node:test';

const read = file => readFileSync(new URL('../../' + file, import.meta.url), 'utf8').replaceAll('\r\n', '\n');
const mac = read('scripts/package-zgx-macos.sh');
const linux = read('scripts/package-linux.sh').split("<<'INSTALL'\n")[1].split('\nINSTALL\n')[0];
const windows = read('dist/windows/wavex.iss');
const installer = read('edge/src/install.sh');

test('Windows background launches require a packaged build before update completion or engine startup', () => {
    const main = read('apps/zgx/src/main.rs');
    const background = main.slice(main.indexOf('let background = autostart::asked'), main.indexOf('windows_install::complete_if_needed'));
    assert.match(background, /let background = autostart::asked.*;\s+if background && !autostart::can_start\(\)/);
    const login = read('apps/zgx/src/autostart.rs');
    assert.match(login, /packaged\(crate::dev::ON, crate::about::APP_VERSION\)/);
    assert.match(login, /InstallKind::WindowsPortable/);
});

test('Windows setup can create a new login command but cannot replace one or clear a system disable', () => {
    const registry = windows.split('[Registry]')[1].split('[Run]')[0];
    const run = registry.split('\n').find(line => line.includes('Subkey: "{#RunKey}"'));
    assert.match(run, /Flags: createvalueifdoesntexist\b/);
    assert.match(run, /Tasks: autostart/);
    assert.doesNotMatch(registry, /Subkey: "\{#RunApprovedKey\}"/);
    assert.match(windows, /Name: "autostart"; .*Check: OfferAutostart/);
    const offer = windows.split('function OfferAutostart: Boolean;')[1]?.split('end;')[0] ?? '';
    assert.match(offer, /not RegKeyExists\(HKEY_CURRENT_USER, '.*\\Uninstall\\\{42D40DA0-832C-4E90-9AA4-FE1FB6682BDF\}_is1'\)/);
    for (const key of ['RunKey', 'RunApprovedKey']) {
        assert.ok(offer.includes("not RegValueExists(HKEY_CURRENT_USER, '{#" + key + "}', 'Wavex')"));
    }
});

test('Windows uninstall only removes this installation’s exact background command and its approval', () => {
    const uninstall = windows.split('procedure CurUninstallStepChanged')[1];
    assert.match(uninstall, /RegQueryStringValue\(HKEY_CURRENT_USER, '\{#RunKey\}', 'Wavex', Command\)/);
    assert.match(uninstall, /CompareText\(Command, ExpandConstant\('"\{app\}\\wavex\.exe" --background'\)\) = 0/);
    assert.match(uninstall, /then\s+begin\s+RegDeleteValue\(HKEY_CURRENT_USER, '\{#RunKey\}', 'Wavex'\);\s+RegDeleteValue\(HKEY_CURRENT_USER, '\{#RunApprovedKey\}', 'Wavex'\);\s+end;/);
});

function decision(source, name, args) {
    const body = source.match(new RegExp('^' + name + '\\(\\) \\{\\n[\\s\\S]*?^\\}', 'm'))?.[0];
    assert.ok(body, 'missing ' + name);
    const bash = process.env.TEST_BASH || 'bash';
    const result = spawnSync(bash, ['--noprofile', '--norc', '-c', 'set -eu\n' + body + '\n' + name + ' "$@"', 'test', ...args],
        { encoding: 'utf8', env: { PATH: process.env.PATH, SystemRoot: process.env.SystemRoot || '' } });
    assert.ifError(result.error);
    return result;
}

test('the packaged installer checks the KVM device and access as the installing user', () => {
    assert.match(linux, /-c \/dev\/kvm/);
    assert.match(linux, /-r \/dev\/kvm/);
    assert.match(linux, /-w \/dev\/kvm/);
    assert.doesNotMatch(linux, /\b(sudo|usermod|modprobe|chown|chmod)\b/);
    assert.match(linux, /\nkvm_notice "\$kvm"\n/);
});

test('Linux installers never overwrite a user unit or re-enable a disabled service on upgrade', () => {
    // Inspect both installation paths as text. Never execute the installers.
    for (const script of [linux, installer]) {
        assert.doesNotMatch(script, />\s*".*\/wavex\.service"/);
        if (script === linux) {
            assert.doesNotMatch(script, /\bsystemctl\b/);
            continue;
        }
        const firstInstall = script.slice(script.indexOf('if [ "$upgrading" = 0 ]'), script.indexOf('systemctl --user enable'));
        assert.match(firstInstall, /"\$load_state" = not-found/);
        assert.match(firstInstall, /ln -T "\$candidate" "\$unit"/);
        assert.match(script, /cmp -s "\$candidate" "\$unit"[\s\S]+systemctl --user is-enabled wavex\.service[\s\S]+systemctl --user is-active --quiet wavex\.service[\s\S]+systemctl --user try-restart wavex\.service/);
        assert.doesNotMatch(script, /^\s*systemctl --user (?:start|restart)\b/m);
    }
});

// Supply every file predicate and service response in memory. Disable
// command lookup so unexpected commands cannot reach host utilities.
function serviceDecision(overrides) {
    const upgrade = installer.match(/^upgrading=0\n[\s\S]*?^fi$/m)?.[0];
    const policy = installer.match(/^  service=preserved\n[\s\S]*?^  fi$/m)?.[0];
    assert.ok(upgrade && policy);
    assert.ok(installer.indexOf(upgrade) < installer.indexOf('ln -sfn "$dest"'));
    const fake = `set -eu
unset PATH
app_root=app unit=owned candidate=new USER=tester
function [ {
    case "$*" in
        '-e app/current ]') test "$current" = present ;;
        '-L app/current ]') test "$current" = dangling ;;
        '-f owned ]') test "$kind" != absent ;;
        '! -L owned ]') test "$kind" != symlink ;;
        *) builtin [ "$@" ;;
    esac
}
ln() { test "$*" = '-T new owned' && test "$kind" = absent && echo create; }
cmp() { test "$*" = '-s new owned' && test "$kind" != edited; }
rm() { test "$*" = '-f new'; }
loginctl() { echo "$*"; }
systemctl() {
    case "$*" in
        '--user show --property=LoadState --value wavex.service') echo "$load"; return "$load_status" ;;
        '--user show --property=FragmentPath --value wavex.service') echo "$fragment" ;;
        '--user show --property=DropInPaths --value wavex.service') echo "$dropins"; return "$dropin_status" ;;
        '--user is-enabled wavex.service') echo "$enabled"; test "$enabled" != disabled ;;
        '--user is-active --quiet wavex.service') test "$active" = yes ;;
        *) echo "$*" ;;
    esac
}`;
    const result = spawnSync(process.env.TEST_BASH || 'bash',
        ['--noprofile', '--norc', '-c', [fake, upgrade, policy, 'echo "$service"'].join('\n')], {
            encoding: 'utf8',
            env: { SystemRoot: process.env.SystemRoot || '', PATH: process.env.PATH,
                current: 'present', load: 'loaded', kind: 'original', fragment: 'owned',
                dropins: '', enabled: 'enabled', active: 'yes', load_status: '0', dropin_status: '0', ...overrides },
        });
    assert.ifError(result.error);
    assert.equal(result.status, 0, result.stderr);
    return result.stdout.trim().split(/\r?\n/);
}

test('only a new installation with a vacant unit starts headless and requests linger', () => {
    for (const load_status of ['0', '4']) {
        assert.deepEqual(serviceDecision({ current: 'absent', load: 'not-found', kind: 'absent', load_status }), [
            'create', '--user daemon-reload', '--user enable --now wavex.service', 'enable-linger tester', 'running',
        ]);
    }
});

test('an upgrade refreshes the active enabled original unit with try-restart', () => {
    assert.deepEqual(serviceDecision({}), ['--user try-restart wavex.service', 'running']);
});

for (const [label, state] of Object.entries({
    'removed unit': { load: 'not-found', kind: 'absent' },
    'dangling current link': { current: 'dangling', load: 'not-found', kind: 'absent' },
    'occupied unit path': { current: 'absent', load: 'not-found', kind: 'symlink' },
    'masked unit': { current: 'absent', load: 'masked', kind: 'absent' },
    'unavailable manager': { current: 'absent', load: '', kind: 'absent', load_status: '1' },
    'failed load query': { load_status: '1' },
    'ambiguous manager failure': { current: 'absent', kind: 'absent', load: 'not-found', load_status: '1' },
    'existing unit before first install': { current: 'absent' },
    'foreign fragment': { fragment: 'elsewhere' },
    'symlink': { kind: 'symlink' },
    'edited unit': { kind: 'edited' },
    'drop-in override': { dropins: 'override.conf' },
    'failed drop-in query': { dropin_status: '1' },
    'disabled service': { enabled: 'disabled' },
    'static service': { enabled: 'static' },
    'stopped service': { active: 'no' },
})) {
    test('curl installer preserves ' + label, () => {
        assert.deepEqual(serviceDecision(state), ['preserved']);
    });
}

for (const state of ['missing', 'denied', 'accessible']) {
    test('KVM ' + state + ' is advisory', () => {
        const { status, stderr, stdout } = decision(linux, 'kvm_notice', [state]);
        assert.equal(status, 0);
        assert.equal(stdout, '');
        if (state === 'accessible') assert.equal(stderr, '');
        else {
            assert.match(stderr, /\/dev\/kvm/);
            assert.match(stderr, state === 'missing' ? /missing/ : /read and write/);
            assert.match(stderr, /Wavex still runs/);
        }
    });
}

test('the login item is packaged and signed inside the app for either signing mode', () => {
    assert.match(mac, /Contents\/Library\/LoginItems\/Wavex Login\.app/);
    assert.match(mac, /<string>codes\.wavex\.app\.login<\/string>/);
    assert.match(mac, /<key>LSBackgroundOnly<\/key>\s*<true\/>/);
    assert.match(mac, /clang .*login_item\.m/);
    assert.equal(mac.match(/^  codesign .*"\$LOGIN"$/gm)?.length, 2);
    const helper = read('apps/zgx/native/login_item.m');
    assert.match(helper, /@\[@"--background"\]/);
    assert.match(helper, /openApplicationAtURL:/);
    assert.match(helper, /activates = NO/);
    assert.match(helper, /runningApplicationsWithBundleIdentifier:/);
    const bridge = read('apps/zgx/native/autostart.m');
    assert.match(bridge, /SMAppService loginItemServiceWithIdentifier:@"codes\.wavex\.app\.login"/);
    assert.match(bridge, /SMAppServiceStatusRequiresApproval/);
    assert.match(read('apps/zgx/build.rs'), /framework=ServiceManagement/);
});

test('hypervisor entitlement is opt-in and limited to the engine', () => {
    const base = read('dist/macos/Wavex.entitlements');
    const elevated = read('dist/macos/Wavex-Hypervisor.entitlements');
    assert.doesNotMatch(base, /security\.hypervisor/);
    assert.match(elevated, /<key>com\.apple\.security\.hypervisor<\/key>\s*<true\/>/);
    assert.equal(elevated.replace(/\s*<key>com\.apple\.security\.hypervisor<\/key>\s*<true\/>/, ''), base);
    assert.match(mac, /codesign --entitlements "\$ENGINE_ENTITLEMENTS".*Wavex Engine"/);
    assert.doesNotMatch(mac, /codesign .*ENGINE_ENTITLEMENTS.*"\$(?:APP|LOGIN)"$/m);
});

test('the regular signing modes never require permission and opt-in fails closed', () => {
    for (const id of ['', '-', 'synthetic identity']) {
        const normal = decision(mac, 'engine_entitlements', ['0', id]);
        assert.equal(normal.status, 0);
        assert.equal(normal.stdout.trim(), 'Wavex.entitlements');
        const opt = decision(mac, 'engine_entitlements', ['1', id]);
        if (id === 'synthetic identity') {
            assert.equal(opt.status, 0);
            assert.equal(opt.stdout.trim(), 'Wavex-Hypervisor.entitlements');
        } else assert.notEqual(opt.status, 0);
    }
    assert.notEqual(decision(mac, 'engine_entitlements', ['maybe', 'synthetic identity']).status, 0);
});
