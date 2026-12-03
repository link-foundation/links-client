// Run the same queries through clink and the test emulator (js/tests/support/fake-clink.js)
// and print where their outputs differ.
// Usage: DOTNET_GCHeapHardLimit=0x20000000 node experiments/compare_fake_clink.mjs
import { execFileSync } from 'child_process';
import fs from 'fs';
import os from 'os';
import path from 'path';
import { FakeClink } from '../js/tests/support/fake-clink.js';

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'links-client-compare-'));
const db = path.join(dir, 'compare.links');
const fake = new FakeClink();
const create = { changes: true, autoCreateMissingReferences: true };
const steps = [
  ['() ((type: type type) (menu-item: type menu-item) (user: type user))', create],
  ['() ((home: menu-item home) (settings: menu-item settings))', create],
  ['() ((settings home))', create],
  ['() ((home home))', create],
  ['() ((loop: loop loop))', create],
  ["() (('2': x y))", create],
  ['(((home: $s $t)) ((home: $s $t)))', { changes: true }],
  ['(((missing: $s $t)) ((missing: $s $t)))', { changes: true }],
  ['(((99: $s $t)) ((99: $s $t)))', { changes: true }],
  ['(((0: $s $t)) ((0: $s $t)))', { changes: true }],
  ['(((7: $s $t)) ((7: $s $t)))', { changes: true }],
  ['() ((S.1: S a) (S: sequence S) (S.2: S.1 b))', create],
  ['(((settings: $s $t)) ((settings: menu-item home)))', create],
  ['(((home: $s $t)) ())', { changes: true }],
  ['((($i: $s $t)) (($i: $s $t)))', { after: true }],
  // a new name for an existing pair renames the link; an address aliases a named link
  ['() ((a: x y))', create],
  ['() ((b: x y))', create],
  ['() ((zz: 1 2))', create],
  // a name in use with another pair is redefined
  ['() ((zz: y x))', create],
  // update in place, then an existing anonymous pair
  ['(((zz: $s $t)) ((zz: x x)))', create],
  ['() ((type type))', create],
  // a two-cycle (ca: cb x) (cb: ca y), then deleting one side deletes both
  ['() ((ca: cb x) (cb: ca y))', create],
  ['(((cb: $s $t)) ())', { changes: true }],
  ['(((loop: $s $t)) ())', { changes: true }],
  ['((($i: $s $t)) (($i: $s $t)))', { after: true }],
  ['((($i: $s $t)) ())', { changes: true }],
  ['((($i: $s $t)) (($i: $s $t)))', { after: true }]
];
const sort = text => text.split('\n').filter(Boolean).sort().join('\n');
let differences = 0;
try {
  for (const [query, options] of steps) {
    const args = [query, '--db', db];
    if (options.changes) args.push('--changes');
    if (options.after) args.push('--after');
    if (options.autoCreateMissingReferences) args.push('--auto-create-missing-references');
    let real;
    try {
      real = execFileSync('clink', args, { encoding: 'utf8', timeout: 60000 }).trim();
    } catch (error) {
      real = `ERROR ${(error.stderr || error.message).trim().split('\n')[0]}`;
    }
    let emulated;
    try {
      emulated = fake.run(query, options);
    } catch (error) {
      emulated = `ERROR ${error.message}`;
    }
    const same = sort(real) === sort(emulated);
    // clink reuses freed addresses in another order than the emulator
    const anonymous = text => sort(text.replace(/(?<![\w'])\d+(?![\w'])/g, 'N'));
    const sameShape = anonymous(real) === anonymous(emulated);
    if (!sameShape) differences += 1;
    console.log(`${same ? 'same' : sameShape ? 'same up to addresses' : 'DIFF'}  ${query}`);
    if (!sameShape) console.log(`  clink:\n    ${real.split('\n').join('\n    ')}\n  fake:\n    ${emulated.split('\n').join('\n    ')}`);
  }
} finally {
  fs.rmSync(dir, { recursive: true, force: true });
}
console.log(`${differences} difference(s)`);
