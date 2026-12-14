// Only the download decision runs. All paths, responses and archive bytes are synthetic.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import test from 'node:test';

const source = readFileSync(new URL('../../edge/src/install.sh', import.meta.url), 'utf8').replaceAll('\r\n', '\n');
const version = '1.2.3';
const file = `wavex-${version}-linux-x86_64.tar.gz`;
const arm = `wavex-${version}-linux-aarch64.tar.gz`;
const bytes = 'synthetic archive';
const sha256 = createHash('sha256').update(bytes).digest('hex');
const metadata = {
    version, minimumMacOS: '13.0',
    files: { [arm]: { sha256: 'a'.repeat(64) }, [file]: { sha256 } },
};
const manifest = JSON.stringify(metadata, null, 2);

function decide(overrides = {}) {
    const parser = source.match(/^manifest_sha256\(\) \{\n[\s\S]*?^\}$/m)?.[0];
    const resolve = source.match(/^ver="\$\(curl .*\n[\s\S]*?^file="wavex-.*"$/m)?.[0];
    const block = source.match(/^  echo "downloading wavex .*\n([\s\S]*?^  tar -xzf .*?$)/m)?.[1];
    assert.ok(parser && resolve && block);
    assert.match(source, /if \[ -x "\$dest\/wavex" \]; then\n  echo .*relinking\."\nelse\n  tmp=/);
    const digest = createHash('sha256').update(overrides.bytes ?? bytes).digest('hex');
    const fake = `set -eu
unset PATH
tmp=scratch dest=destination plat=linux
curl() {
    case "$*" in
        "-fsSL $BASE/releases/latest.txt")
            printf '%s' "$latest"
            return "$latest_status" ;;
        "-fsSL $BASE/releases/manifest-$latest.json")
            printf '%s' "$metadata"
            return "$manifest_status" ;;
        "-fSL --progress-bar $BASE/releases/$artifact -o $tmp/$artifact")
            echo download ;;
        *) echo "unexpected request: $*" >&2; return 90 ;;
    esac
}
sha256sum() {
    test "$*" = "$tmp/$file" || return 91
    printf '%s  %s\\n' "$digest" "$1"
    return "$hash_status"
}
shasum() {
    test "$*" = "-a 256 $tmp/$file" || return 91
    printf '%s  %s\\n' "$digest" "$3"
}
case "$hash_tool" in
    shasum) unset -f sha256sum ;;
    none) unset -f sha256sum shasum ;;
esac
mkdir() { test "$*" = "-p $dest" && echo mkdir; }
tar() { test "$*" = "-xzf $tmp/$file -C $dest --strip-components=1" && echo extract; }`;
    const result = spawnSync(process.env.TEST_BASH || 'bash',
        ['--noprofile', '--norc', '--posix', '-c', [fake, parser, resolve, block].join('\n')], {
            encoding: 'utf8',
            env: { SystemRoot: process.env.SystemRoot || '', PATH: process.env.PATH,
                BASE: 'https://release.invalid', latest: version, latest_status: '0',
                arch: 'x86_64', artifact: file, metadata: manifest, digest,
                manifest_status: '0', hash_status: '0', hash_tool: 'sha256sum', ...overrides },
        });
    assert.ifError(result.error);
    return result;
}

function accepts(input) {
    const result = decide(input);
    assert.equal(result.status, 0, result.stderr);
    assert.deepEqual(result.stdout.trim().split(/\r?\n/), ['download', 'mkdir', 'extract']);
}

test('published manifest verifies the requested Linux file before extraction', () => {
    accepts();
    accepts({ arch: 'aarch64', artifact: arm, metadata: JSON.stringify({ files: { [arm]: { sha256 } }, version }) });
});

test('a failed or unsafe latest version never becomes an archive or destination path', () => {
    for (const input of [{ latest_status: '18' }, { latest: '' }, { latest: '../1.2.3' }, { latest: '1.2.3\n4' }]) {
        const result = decide(input);
        assert.notEqual(result.status, 0);
        assert.equal(result.stdout, '');
        assert.doesNotMatch(result.stderr, /unexpected request|manifest/);
    }
});

test('an explicit file mirror can still supply an old archive without a manifest', () => {
    accepts({ BASE: 'file:///fixture', metadata: '', manifest_status: '37' });
});

test('shasum can verify the archive on systems without sha256sum', () => {
    accepts({ hash_tool: 'shasum' });
});

for (const [label, input] of Object.entries({
    'missing remote manifest': { metadata: '', manifest_status: '22' },
    'failed transfer with complete-looking metadata': { manifest_status: '18' },
    'unreadable remote response': { manifest_status: '37' },
    'wrong version': { metadata: manifest.replace('"1.2.3"', '"1.2.30"') },
    'different architecture': { metadata: manifest.replace(file, file + '.old') },
    'filename with a near match': { metadata: manifest.replace(file, file.replace('.', 'x')) },
    'wrong digest for this architecture': { arch: 'aarch64', artifact: arm },
    'missing digest': { metadata: manifest.replace(`"sha256": "${sha256}"`, '') },
    'short digest': { metadata: manifest.replace(sha256, sha256.slice(1)) },
    'non-hex digest': { metadata: manifest.replace(sha256, 'z'.repeat(64)) },
    'duplicate file': { metadata: manifest.replace(arm, file) },
    'duplicate version': { metadata: manifest.replace('{', '{"version":"9.9.9",') },
    'duplicate checksum': { metadata: manifest.replace(`"${sha256}"`, `"${sha256}", "sha256":"${sha256}"`) },
    'nested files object': { metadata: JSON.stringify({ version, extra: metadata }) },
    'truncated manifest': { metadata: manifest.slice(0, -1) },
    'trailing data': { metadata: manifest + '{}' },
    'modified archive': { bytes: bytes + '!' },
    'failed checksum command': { hash_status: '1' },
    'no SHA-256 tool': { hash_tool: 'none' },
    'modified archive checked with shasum': { hash_tool: 'shasum', bytes: 'changed' },
    'modified local archive with a manifest': { BASE: 'file:///fixture', bytes: 'changed' },
})) {
    test('no destination or extraction for ' + label, () => {
        const result = decide(input);
        assert.notEqual(result.status, 0);
        assert.doesNotMatch(result.stdout, /mkdir|extract/);
        assert.match(result.stderr, /wavex install: .*?(manifest|checksum)/i);
    });
}
