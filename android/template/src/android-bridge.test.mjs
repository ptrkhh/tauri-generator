// node android/template/src/android-bridge.test.mjs: android-bridge.js against
// a fake __webwrap port, as Files.kt drives it. Run by the android workflow.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const sent = [];
const port = { postMessage: (message) => sent.push(message) };
const window = { __webwrap: port };
window.top = window;
// Same realm, so `instanceof ArrayBuffer` holds as in the WebView.
new Function('window', readFileSync(new URL('./android-bridge.js', import.meta.url), 'utf8'))(window);
const bridge = window.__webwrapBridge;
const fromApp = (data) => port.onmessage({ data });
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
assert.deepEqual(JSON.parse(sent.shift()), { type: 'webwrap-hello' });

// A file in two chunks, its size wrong (too small): it grows, and each chunk is acknowledged.
const files = [];
bridge.addEventListener('sharedbufferreceived', (event) => files.push(event));
fromApp(JSON.stringify({ type: 'webwrap-file', token: 't1', name: 'a.psd', size: 3 }));
fromApp(new Uint8Array([1, 2, 3]).buffer);
fromApp(new Uint8Array([4, 5]).buffer);
assert.deepEqual(sent.splice(0).map((m) => JSON.parse(m)), [
  { type: 'webwrap-chunk-ack', token: 't1' },
  { type: 'webwrap-chunk-ack', token: 't1' },
]);
fromApp(JSON.stringify({ type: 'webwrap-file-end', token: 't1', ok: true }));
assert.equal(files.length, 1);
assert.deepEqual(files[0].additionalData, { type: 'webwrap-file', token: 't1', name: 'a.psd', size: 5 });
assert.deepEqual([...new Uint8Array(files[0].getBuffer(), 0, 5)], [1, 2, 3, 4, 5]);

// A file or a save buffer too large for memory is reported, not left waiting.
fromApp(JSON.stringify({ type: 'webwrap-file', token: 't9', name: 'huge.psd', size: 2 ** 53 }));
fromApp(new Uint8Array([1]).buffer);
fromApp(JSON.stringify({ type: 'webwrap-save-buffer', token: 't9', save: 3, size: 2 ** 53 }));
assert.deepEqual(sent.splice(0).map((m) => JSON.parse(m)), [
  { type: 'webwrap-file-abort', token: 't9' },
  { type: 'webwrap-save-abort', save: 3 },
]);
assert.equal(files.length, 1);

// A failed read delivers nothing.
fromApp(JSON.stringify({ type: 'webwrap-file', token: 't2', name: 'b.psd', size: -1 }));
fromApp(JSON.stringify({ type: 'webwrap-file-end', token: 't2', ok: false }));
assert.equal(files.length, 1);
sent.length = 0;

// A save: the page fills the buffer and commits; the bytes go first, in
// acknowledged chunks (4 MiB), then the commit; a post after it waits.
const size = (4 << 20) + 10;
fromApp(JSON.stringify({ type: 'webwrap-save-buffer', token: 't1', save: 7, size }));
const shared = files[1].getBuffer();
assert.equal(shared.byteLength, size);
new Uint8Array(shared).fill(9);
bridge.postMessage(JSON.stringify({ type: 'webwrap-save-commit', token: 't1', save: 7 }));
bridge.postMessage(JSON.stringify({ type: 'webwrap-ready' }));
await tick();
assert.equal(sent.length, 1);
assert.equal(sent[0].byteLength, 4 << 20);
fromApp(JSON.stringify({ type: 'webwrap-save-ack', ok: true }));
await tick();
assert.equal(sent[1].byteLength, 10);
assert.equal(new Uint8Array(sent[1])[9], 9);
fromApp(JSON.stringify({ type: 'webwrap-save-ack', ok: true }));
await tick();
assert.deepEqual(sent.slice(2).map((m) => JSON.parse(m).type), ['webwrap-save-commit', 'webwrap-ready']);

// Other messages reach the page's listeners.
const messages = [];
bridge.addEventListener('message', (event) => messages.push(event.data));
fromApp(JSON.stringify({ type: 'webwrap-save-result', token: 't1', ok: true }));
assert.deepEqual(messages, [{ type: 'webwrap-save-result', token: 't1', ok: true }]);
console.log('android-bridge.js: all checks passed');
