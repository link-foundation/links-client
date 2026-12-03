// Smoke test of ILinks/RecursiveLinks (explicit sequences, cycle-safe reads) against a real clink.
// Usage: DOTNET_GCHeapHardLimit=0x20000000 node experiments/smoke_js_recursive.mjs
import os from 'os';
import path from 'path';
import fs from 'fs/promises';
import RecursiveLinks from '../js/src/api/recursive-links.js';

const r = new RecursiveLinks(null, { typesPath: undefined });
console.log(r.toLinksNotation([[1, 2], [3, 4]]), r.toLinksNotation({ '1': [1, { '2': [5, 6] }, 3, 4] }), r.toLinksNotation([['a b', "it's"]]));
console.log(JSON.stringify(r.parseLinksNotation('((1 2) (3 4))')), JSON.stringify(r.parseLinksNotation("(('1': 1 ('2': 5 6) 3 4))")), JSON.stringify(r.parseLinksNotation('(1 2 3)')));

const dir = await fs.mkdtemp(path.join(os.tmpdir(), 'links-client-rec-'));
try {
  const rl = new RecursiveLinks(path.join(dir, 'rec.links'));
  const links = rl.getLinks();
  console.log('nested array', await rl.createFromNestedArray([[1, 2], [[1, 2], 'x'], ['a', 'b', 'c']]));
  console.log('nested object', await rl.createFromNestedObject({ colors: ['red', 'green', 'blue', 'green'], pair: ['red', 'blue'], '1': [1, { '2': ['p', 'q'] }, 3, 4] }));
  console.log('readSequence colors', await rl.readSequence('colors'));
  console.log('readSequence 1', await rl.readSequence('1'));
  console.log('readAsNested 1', JSON.stringify(await rl.readAsNested('1')));
  // Bare numbers are addresses: here 5 and 6 are the addresses of two type markers,
  // so ('3': 5 6) would rename the marker that owns that pair. It must be refused.
  const five = await rl.db.readLink(5);
  const six = await rl.db.readLink(6);
  console.log('address 5 and 6 are', five && five.id, six && six.id);
  try {
    await rl.createFromNestedObject({ '3': [5, 6] });
    console.log('ERROR: aliasing create was not refused');
  } catch (error) {
    console.log('aliasing create refused:', error.message);
  }
  // A self-loop and a two-cycle are legal data
  const self = await links.create(['loop', 'loop', 'loop']);
  // (ca: cb x) auto-creates the point cb; turning cb into (cb: ca y) is an update
  const a = await links.create(['ca', 'cb', 'x']);
  const b = await links.update(['cb'], ['ca', 'y']);
  console.log('created', self, a, b);
  console.log('readAsNested loop', JSON.stringify(await rl.readAsNested('loop')));
  console.log('readAsNested ca', JSON.stringify(await rl.readAsNested('ca')));
  console.log('count any', await links.count([links.constants.Any, links.constants.Any, links.constants.Any]), 'null', await links.count([links.constants.Null]));
  console.log('count source ca', await links.count(['ca', links.constants.Any]));
  console.log('update', await links.update(['ca'], ['ca', 'z']));
  console.log('delete', await links.delete(['ca']));
  console.log('after', (await rl.db.readAllLinks()).map(l => `(${l.id}: ${l.source} ${l.target})`).join(' '));
} finally {
  await fs.rm(dir, { recursive: true, force: true });
}
