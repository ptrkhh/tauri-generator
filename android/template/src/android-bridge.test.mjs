// node android/template/src/android-bridge.test.mjs: android-bridge.js against
// a fake __webwrap port, as Files.kt drives it. Run by the android workflow.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const src = readFileSync(new URL('./android-bridge.js', import.meta.url), 'utf8');

// A link: `download` undefined means no download attribute.
class FakeTarget {
  dispatchEvent(event) {
    this.dispatched = event.type;
    return true;
  }
}
class FakeAnchor extends FakeTarget {
  constructor(href, download, isConnected = false) {
    super();
    Object.assign(this, { href, download, isConnected });
  }
  hasAttribute(name) {
    return name === 'download' && this.download !== undefined;
  }
  click() {
    this.clicked = true;
  }
  closest() {
    return this;
  }
}
/** url -> the bytes fetch answers with. */
const bodies = new Map();
let urls = 0;
/** A window with what the bridge uses, its own link class, the bridge run in it. */
const load = (extra) => {
  const win = {
    HTMLAnchorElement: class extends FakeAnchor {},
    EventTarget: FakeTarget,
    Blob,
    URL: { createObjectURL: () => `blob:https://site/${++urls}`, revokeObjectURL() {} },
    location: { ancestorOrigins: [] },
    clicks: [],
    addEventListener: (type, listener, capture) => type === 'click' && capture && win.clicks.push(listener),
    fetch: async (url) => ({ arrayBuffer: async () => bodies.get(url).slice(0) }),
    ...extra,
  };
  win.top ??= win;
  // Same realm, so `instanceof ArrayBuffer` holds as in the WebView.
  new Function('window', src)(win);
  return win;
};

const sent = [];
const port = { postMessage: (message) => sent.push(message) };
const window = load({ __webwrap: port });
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
sent.length = 0;

// ---- Downloads: blob: and data: links go to the app, one at a time ----------
const link = (href, download, connected) => new window.HTMLAnchorElement(href, download, connected);
const click = (a) => ({ composedPath: () => [{}, a], preventDefault: () => (a.prevented = true) });

// A link never added to the page, clicked by script, its blob revoked at
// once: caught, not followed, and read from the page's own blob.
const url = window.URL.createObjectURL(new Blob([new Uint8Array([7, 8, 9])]));
const first = link(url, 'a.png');
first.click();
window.URL.revokeObjectURL(url);
assert.equal(first.clicked, undefined);
await tick();
assert.deepEqual(JSON.parse(sent.shift()), { type: 'webwrap-download', size: 3, name: 'a.png' });
// Another, dispatched, a data: URL: it waits for the first.
const second = link('data:,h%C3%A9', '');
assert.equal(second.dispatchEvent({ type: 'click' }), false);
assert.equal(second.dispatched, undefined);
await tick();
assert.equal(sent.length, 0);
// The app answers the first: its bytes go in acknowledged chunks, then the commit.
fromApp(JSON.stringify({ type: 'webwrap-save-buffer', token: 'download', save: 21, size: 3 }));
await tick();
assert.deepEqual([...new Uint8Array(sent.shift())], [7, 8, 9]);
fromApp(JSON.stringify({ type: 'webwrap-save-ack', ok: true }));
await tick();
assert.deepEqual(JSON.parse(sent.shift()), { type: 'webwrap-save-commit', token: 'download', save: 21 });
// Its result is the bridge's own, not the page's; then the second goes.
fromApp(JSON.stringify({ type: 'webwrap-save-result', token: 'download', ok: true }));
assert.equal(messages.length, 1);
assert.deepEqual(JSON.parse(sent.shift()), { type: 'webwrap-download', size: 3, name: 'download' });
fromApp(JSON.stringify({ type: 'webwrap-save-buffer', token: 'download', save: 22, size: 3 }));
await tick();
assert.deepEqual([...new Uint8Array(sent.shift())], [0x68, 0xc3, 0xa9]);
fromApp(JSON.stringify({ type: 'webwrap-save-ack', ok: true }));
await tick();
sent.length = 0;
fromApp(JSON.stringify({ type: 'webwrap-save-result', token: 'download', ok: true }));
assert.equal(sent.length, 0);

// A link in the page (here in a shadow root): its click is caught and its
// default prevented. A base64 data: URL, then a blob: URL from elsewhere
// (fetched); cancelling the first drops the second.
const third = link('data:image/png;base64,AAEC', 'b.png', true);
window.clicks[0](click(third));
bodies.set('blob:https://site/worker', new Uint8Array([5]).buffer);
window.clicks[0](click(link('blob:https://site/worker', 'c.png', true)));
assert.ok(third.prevented);
await tick();
assert.deepEqual(JSON.parse(sent.shift()), { type: 'webwrap-download', size: 3, name: 'b.png' });
fromApp(JSON.stringify({ type: 'webwrap-save-result', token: 'download', ok: false }));
await tick();
assert.equal(sent.length, 0);
// A buffer for a download the bridge does not have is given back.
fromApp(JSON.stringify({ type: 'webwrap-save-buffer', token: 'download', save: 23, size: 1 }));
assert.deepEqual(JSON.parse(sent.shift()), { type: 'webwrap-save-abort', save: 23 });

// Anything else is the page's: a link with no download attribute, a web
// download, another event.
const plain = link('blob:https://site/1');
plain.click();
const web = link('https://site/f.zip', 'f.zip');
web.click();
const focus = link('data:,hi', 'x');
focus.dispatchEvent({ type: 'focus' });
assert.ok(plain.clicked && web.clicked);
assert.equal(focus.dispatched, 'focus');
window.clicks[0](click(link('https://site/f.zip', 'f.zip', true)));
await tick();
assert.equal(sent.length, 0);

// Photopea's frame in the shell page hands its downloads to the shell.
const posted = [];
const frame = load({
  top: {},
  parent: { postMessage: (...args) => posted.push(args) },
  location: { ancestorOrigins: ['https://tauri.localhost'] },
});
assert.equal(frame.__webwrapBridge, undefined);
new frame.HTMLAnchorElement(frame.URL.createObjectURL(new Blob([new Uint8Array([7, 8, 9])])), 'c.png').click();
await tick();
assert.equal(posted.length, 1);
const [message, target, transfer] = posted[0];
assert.equal(target, 'https://tauri.localhost');
assert.deepEqual({ ...message, bytes: [...new Uint8Array(message.bytes)] }, { type: 'webwrap-download', name: 'c.png', bytes: [7, 8, 9] });
assert.deepEqual(transfer, [message.bytes]);
// A frame in any other page is left alone.
const other = load({ top: {}, parent: {}, location: { ancestorOrigins: ['https://elsewhere.example'] } });
const kept = new other.HTMLAnchorElement('data:,d', 'd.png');
kept.click();
assert.ok(kept.clicked);
console.log('android-bridge.js: all checks passed');
