#!/usr/bin/env node
// M1c proof (PLAN §11): the WASM build gives what the CLI gives. Each case is assembled twice, by `cuasm --list
// --sym --debug X.asm` in one folder and by the WASM's assemble() with the same request in a copy of it; the two
// folders must then hold the same files with the same bytes (binaries, tapes, listings, symbols, debug info),
// and the exit codes and diagnostics must be equal.
//
// Cases: Calc-U-1403's cuasm fixtures (gate 4's, with their frozen include), the SDK's c1403 template and its
// PC-1403 ROM sources, and this repo's golden sources (errors included).
//
// Usage: oracle/m1c_wasm.js [--cuasm PATH] [--wasm DIR]
//   defaults: target/release/cuasm, target/cuasm-wasm (tools/build-wasm.sh)
// Env: CALCU_DIR (default ../Calc-U), CALCU_SDK (default ../Calc-U-SDK)
'use strict';
const fs = require('fs');
const os = require('os');
const path = require('path');
const { spawnSync } = require('child_process');

const REPO = path.resolve(__dirname, '..');
const arg = (name, dflt) => {
    const i = process.argv.indexOf(name);
    return i > 0 ? path.resolve(process.argv[i + 1]) : dflt;
};
const CUASM = arg('--cuasm', path.join(REPO, 'target', 'release', 'cuasm'));
const WASM = arg('--wasm', path.join(REPO, 'target', 'cuasm-wasm'));
const CALCU = process.env.CALCU_DIR || path.join(REPO, '..', 'Calc-U');
const SDK = process.env.CALCU_SDK || path.join(REPO, '..', 'Calc-U-SDK');

// [name, main source, {file name in the folder: path}, defines]
function cases() {
    const out = [];
    const fixtures = path.join(CALCU, 'products', 'calc-u-1403', 'tests', 'fixtures', 'cuasm');
    const gateInc = path.join(REPO, 'oracle', 'expected', 'm1_gate4_PC1403.inc');
    for (const n of ['count', 'dapdemo', 'data', 'farcall', 'opcodes', 'rom0a'])
        out.push([`calcu:${n}`, `${n}.asm`, { [`${n}.asm`]: path.join(fixtures, `${n}.asm`), 'PC1403.inc': gateInc }]);
    const pc1403 = path.join(SDK, 'machines', 'pc1403');
    const inc = path.join(pc1403, 'include', 'PC1403.inc');
    out.push(['sdk:template', 'main.asm',
              { 'main.asm': path.join(pc1403, 'templates', 'pc1403h-program', 'NAME.asm'), 'PC1403.inc': inc }]);
    const disasm = path.join(pc1403, 'disasm', 'pc1403h');
    for (const f of fs.readdirSync(disasm).filter(f => f.endsWith('.asm')).sort())
        out.push([`sdk:${f}`, f, { [f]: path.join(disasm, f) }]);
    const golden = path.join(REPO, 'crates', 'cuasm', 'tests', 'golden');
    const incs = fs.readdirSync(golden).filter(f => f.endsWith('.inc'));
    for (const f of fs.readdirSync(golden).filter(f => f.endsWith('.asm')).sort()) {
        const files = { [f]: path.join(golden, f) };
        for (const i of incs) files[i] = path.join(golden, i);
        // `; golden: -D NAME=V -D FLAG` on the first line, as the golden test reads it.
        const first = fs.readFileSync(path.join(golden, f), 'utf8').split('\n')[0];
        const defines = first.startsWith('; golden:')
            ? first.slice('; golden:'.length).split('-D').map(d => d.trim()).filter(Boolean) : [];
        out.push([`golden:${f}`, f, files, defines]);
    }
    return out;
}

// Every file under dir: relative path → bytes.
function tree(dir, rel = '') {
    const out = new Map();
    for (const e of fs.readdirSync(path.join(dir, rel), { withFileTypes: true })) {
        const r = path.join(rel, e.name);
        if (e.isDirectory()) for (const [k, v] of tree(dir, r)) out.set(k, v);
        else out.set(r, fs.readFileSync(path.join(dir, r)));
    }
    return out;
}

function main() {
    for (const p of [CUASM, path.join(WASM, 'cuasm_wasm.js')])
        if (!fs.existsSync(p)) { console.error(`missing: ${p}`); return 2; }
    const wasm = require(path.join(WASM, 'cuasm_wasm.js'));
    const read = p => { try { return fs.readFileSync(p); } catch { return null; } };
    const work = fs.mkdtempSync(path.join(os.tmpdir(), 'cuasm-m1c-'));
    let bad = 0, n = 0;
    try {
        for (const [name, main, files, defines = []] of cases()) {
            const missing = Object.values(files).filter(p => !fs.existsSync(p));
            if (missing.length) { console.error(`missing: ${missing.join(', ')}`); return 2; }
            n++;
            const dirs = ['cli', 'wasm'].map(k => path.join(work, String(n), k));
            for (const d of dirs) {
                fs.mkdirSync(d, { recursive: true });
                for (const [f, src] of Object.entries(files)) fs.copyFileSync(src, path.join(d, f));
            }
            const cli = spawnSync(CUASM, [...defines.flatMap(d => ['-D', d]), '--list', '--sym', '--debug', main],
                                  { cwd: dirs[0], encoding: 'utf8' });
            const answer = JSON.parse(wasm.assemble(JSON.stringify(
                { source: main, cwd: dirs[1], defines, list: true, sym: true, debug: true }), read));
            for (const f of answer.files) fs.writeFileSync(f.path, Buffer.from(f.base64, 'base64'));

            const problems = [];
            if (cli.status !== answer.exit) problems.push(`exit ${cli.status} (CLI), ${answer.exit} (WASM)`);
            if (cli.stderr !== answer.rendered) problems.push(`diagnostics differ:\n--- CLI\n${cli.stderr}--- WASM\n${answer.rendered}`);
            const [a, b] = dirs.map(d => tree(d));
            for (const k of new Set([...a.keys(), ...b.keys()])) {
                if (!a.has(k) || !b.has(k)) problems.push(`${k}: only ${a.has(k) ? 'CLI' : 'WASM'}`);
                else if (!a.get(k).equals(b.get(k))) problems.push(`${k}: differs`);
            }
            const written = a.size - Object.keys(files).length;
            console.log(`${name.padEnd(28)} ${problems.length ? 'DIFFERENT' : 'IDENTICAL'} (exit ${cli.status}, ${written} files)`);
            for (const p of problems) console.log(`    ${p}`);
            bad += problems.length > 0;
        }
    } finally {
        fs.rmSync(work, { recursive: true, force: true });
    }
    console.log(`${n - bad}/${n} IDENTICAL (cuasm ${wasm.version()} in WASM)`);
    return bad ? 1 : 0;
}

process.exitCode = main();
