// Run with node --test tests/lyrics-progress.mjs. No live provider or user profile required.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { readFileSync } from 'node:fs';
import ts from 'typescript';
import vm from 'node:vm';

function fixture() {
  const source = readFileSync(new URL('../src/routes/lyrics-store.ts', import.meta.url), 'utf8');
  const { outputText } = ts.transpileModule(source, {compilerOptions: {
    target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS,
  }});
  const exports = {};
  const requests = [];
  const storage = new Map();
  vm.runInNewContext(outputText, {
    exports,
    require: id => {
      assert.equal(id, '@tauri-apps/api/core');
      return {
        Channel: class {},
        invoke: (cmd, args) => new Promise(resolve => {
          assert.equal(cmd, 'song_lyrics');
          requests.push({send: rows => args.onProgress.onmessage(rows),
            finish: (versions, cacheable = true) => resolve({versions, cacheable})});
        })
      };
    },
    localStorage: {
      getItem: key => storage.get(key),
      setItem: (key, value) => storage.set(key, value),
      removeItem: key => storage.delete(key),
    }
  });
  return { ...exports, requests };
}
const song = { id:'sample', title:'A', detail:'B', cover:'' };
const providers = ['lrclib_line', 'better_portato_word'];
const line = { id:'lrclib:line', name:'LRCLIB', synced:true, lines:[{time:5, text:'one'}] };
const word = { id:'better_portato:word', name:'Portato', synced:true, lines:[{time:5, text:'one', words:[{start:5,end:6,text:'one'}]}] };

test('joining a prefetch receives the initial lines, then the better word sync, with a single cache commit', async () => {
  const f = fixture();
  f.prefetchLyrics(song, providers);
  f.requests[0].send([line]);
  const shown = [];
  const fetch = f.fetchLyrics(song, 100, providers, false, rows => shown.push(f.sortLyrics(rows, f.defaultLyricSettings)[0].id));
  assert.equal(f.requests.length, 1);
  assert.equal(f.cachedLyrics(song.id), undefined);
  f.requests[0].send([word]);
  assert.deepEqual(shown, [line.id, word.id]);
  f.requests[0].finish([word, line]);
  await fetch;
  assert.equal(f.cachedLyrics(song.id).rows.length, 2);
});

test('an obsolete prefetch cannot replace a forced refresh', async () => {
  const f = fixture();
  const first = f.fetchLyrics(song, 100, providers);
  const refresh = f.fetchLyrics(song, 100, providers, true);
  f.requests[1].finish([word]);
  await refresh;
  f.requests[0].finish([line]);
  await first;
  assert.equal(f.cachedLyrics(song.id).rows[0].id, word.id);
});

test('a broken timeline remains selectable but cannot displace a valid timeline', () => {
  const f = fixture();
  const broken = {...word, lines:[{...word.lines[0], time:400}]};
  const rows = f.sortLyrics([broken, line], f.defaultLyricSettings, 120);
  assert.equal(rows[0], line);
  assert.equal(rows[1], broken);
  assert.equal(f.sortLyrics([word, line], {...f.defaultLyricSettings, disabled:['better_portato_word']})[0], line);
});

test('a timeout fallback is visible without marking the search fresh', async () => {
  const f = fixture();
  const pending = f.fetchLyrics(song, 100, providers);
  f.requests[0].finish([line], false);
  assert.equal((await pending)[0], line);
  assert.equal(f.cachedLyrics(song.id), undefined);
});
