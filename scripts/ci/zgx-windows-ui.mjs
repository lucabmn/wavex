// zgx qualifies state names with native module paths. Adapt only test lookups
// and their uppercase local key constants, retaining the state name and expected values.
import { copyFileSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const key = /(^[ \t]*local[ \t]+[A-Z][A-Z_0-9]*[ \t]*=[ \t]*|:(?:set_)?state\([ \t]*)(["'])((?:[\w-]+\/)+[\w-]+\.luau)::/gm;

function copy(source, destination) {
    mkdirSync(destination);
    for (const entry of readdirSync(source, { withFileTypes: true })) {
        const from = join(source, entry.name);
        const to = join(destination, entry.name);
        if (entry.isDirectory()) {
            copy(from, to);
        } else if (!entry.isFile()) {
            throw new Error(`Expected a regular file or directory: ${from}`);
        } else if (entry.name.endsWith('.test.luau')) {
            const text = readFileSync(from, 'utf8');
            writeFileSync(to, text.replace(key, (_, prefix, quote, module) =>
                prefix + quote + module.replaceAll('/', '\\\\') + '::'));
        } else {
            copyFileSync(from, to);
        }
    }
}

copy('ui', join(process.argv[2], 'ui'));
