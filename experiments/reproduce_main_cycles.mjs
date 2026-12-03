// Reproduce findings (f) and (a) of issue #28 on the 1.x code:
// - getMenuStructure and deleteMenuItem recurse without a visited set, so a
//   menu link that is its own parent (1 1) or a two-cycle (1 2) (2 1) never
//   finishes;
// - LinkDBService.parseLinks reads clink output with (\d+): (\d+) (\d+), so
//   every link with a name is dropped.
//
// Usage (run from the repository root):
//   mkdir -p /tmp/main-src && git archive main js | tar -x -C /tmp/main-src
//   ln -s "$PWD/js/node_modules" /tmp/main-src/js/node_modules
//   node experiments/reproduce_main_cycles.mjs /tmp/main-src/js
//
// The link database is replaced with an in-memory list, so clink is not
// needed. Each case stops after 3 seconds and reports how many nested calls
// were made by then.
import path from 'path';
import { pathToFileURL } from 'url';

const root = process.argv[2];
if (!root) {
  console.error('usage: node reproduce_main_cycles.mjs <path to the js directory of links-client 1.x>');
  process.exit(2);
}
const modulePath = path.resolve(root, 'src/services/menu-storage-service.js');
const { default: MenuStorageService } = await import(pathToFileURL(modulePath).href);
const { default: LinkDBService } = await import(
  pathToFileURL(path.resolve(root, 'src/services/link-db-service.js')).href
);

// clink 5.x output for a database with two anonymous and two named links
const output = ['(1: 1 1)', '(home: home home)', '(3: home 1)', '(4: 1 3)'].join('\n');
const parsed = new LinkDBService('unused.links').parseLinks(output);
console.log(`parseLinks read ${parsed.length} of 4 links: ${JSON.stringify(parsed)}`);

const cases = {
  'self-loop (1 1)': [{ id: 10, source: 1, target: 1 }],
  'two-cycle (1 2) (2 1)': [
    { id: 10, source: 1, target: 2 },
    { id: 11, source: 2, target: 1 },
  ],
  'root item in a cycle (1 0) (1 2) (2 1)': [
    { id: 10, source: 1, target: 0 },
    { id: 11, source: 1, target: 2 },
    { id: 12, source: 2, target: 1 },
  ],
};

async function run(label, links, operation) {
  const service = new MenuStorageService();
  let calls = 0;
  const original = service.getMenuStructure.bind(service);
  service.getMenuStructure = (parentId) => {
    calls += 1;
    return original(parentId);
  };
  // Yield to the event loop like a real clink call does; without that the
  // recursion never lets the timer run and fills the heap instead.
  // After the time limit every further read fails, which stops the traversal.
  let stopped = false;
  const io = () => new Promise((resolve, reject) => setImmediate(
    () => (stopped ? reject(new Error('stopped')) : resolve())
  ));
  service.linkDB = {
    readAllLinks: async () => { await io(); return links; },
    deleteLink: async () => { await io(); return true; },
  };
  service.loadItemData = async (itemId) => ({ label: `item ${itemId}` });

  const timeout = new Promise((resolve) => setTimeout(() => resolve('timeout'), 3000));
  const traversal = operation(service).then(() => 'finished', (error) => `failed: ${error.message}`);
  const result = await Promise.race([traversal, timeout]);
  stopped = true;
  await traversal;
  console.log(`${operation.name} on ${label}: ${result} after ${calls} nested getMenuStructure calls`);
  return result;
}

const getRoot = function getMenuStructure(service) { return service.getMenuStructure(0); };
const getItem = function getMenuStructureOf1(service) { return service.getMenuStructure(1); };
const deleteItem = function deleteMenuItem(service) { return service.deleteMenuItem(1); };

let unfinished = 0;
for (const [label, links] of Object.entries(cases)) {
  const operation = label.startsWith('root') ? getRoot : getItem;
  if ((await run(label, links, operation)) === 'timeout') unfinished += 1;
}
if ((await run('self-loop (1 1)', cases['self-loop (1 1)'], deleteItem)) === 'timeout') unfinished += 1;

console.log(unfinished > 0 ? `${unfinished} traversals did not finish` : 'all traversals finished');
process.exitCode = unfinished > 0 || parsed.length < 4 ? 1 : 0;
