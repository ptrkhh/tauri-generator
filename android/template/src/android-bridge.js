// WebView2's chrome.webview, as far as photopea.js and generic.js use it,
// over Android's injected __webwrap object (Files.kt). Runs first in every
// trusted main frame. Bytes cross as ArrayBuffer chunks, each acknowledged:
// a file arrives as one "sharedbufferreceived", and a save buffer the page
// filled is sent back when the page commits it. A buffer too large for the
// page's memory is reported (webwrap-file-abort, webwrap-save-abort), so the
// app never waits for an answer that cannot come.
//
// Android's WebView has no downloads, so a link that downloads a blob: or
// data: URL is read here and handed to the app, which asks where to save it
// (token "download" in Files.kt). In Photopea's frame inside the app's shell
// page, which gets this script too, such links go to the shell instead.
(() => {
  const SHELL = 'https://tauri.localhost';
  if (window.top !== window) {
    if (window.location.ancestorOrigins?.[0] === SHELL) {
      catchDownloads((bytes, name) => window.parent.postMessage({ type: 'webwrap-download', name, bytes }, SHELL, [bytes]));
    }
    return;
  }
  const port = window.__webwrap;
  if (!port) return;
  const CHUNK = 4 << 20;
  const listeners = { message: [], sharedbufferreceived: [] };
  const emit = (type, event) => listeners[type].forEach((listener) => listener(event));
  const send = (message) => port.postMessage(JSON.stringify(message));
  /** The file arriving: { info, bytes, at }. */
  let incoming = null;
  /** Resolves with the app's answer to the save chunk in flight. */
  let acked = null;
  /** save id -> the buffer the page fills. */
  const saves = new Map();
  /** Downloads for the app, the first one in hand: { bytes, name }. */
  const downloads = [];

  const abort = () => {
    send({ type: 'webwrap-file-abort', token: incoming.info.token });
    incoming = null;
  };

  const receive = (chunk) => {
    const part = new Uint8Array(chunk);
    let { bytes, at } = incoming;
    if (at + part.length > bytes.length) {
      // The size was unknown or wrong: grow.
      try {
        const grown = new Uint8Array(Math.max(bytes.length * 2, at + part.length));
        grown.set(bytes.subarray(0, at));
        incoming.bytes = bytes = grown;
      } catch {
        return abort();
      }
    }
    bytes.set(part, at);
    incoming.at = at + part.length;
    send({ type: 'webwrap-chunk-ack', token: incoming.info.token });
  };

  port.onmessage = ({ data }) => {
    if (data instanceof ArrayBuffer) return void (incoming && receive(data));
    const message = JSON.parse(data);
    switch (message.type) {
      case 'webwrap-file':
        incoming = { info: message, bytes: new Uint8Array(0), at: 0 };
        try {
          incoming.bytes = new Uint8Array(Math.max(message.size, 0));
        } catch {
          abort();
        }
        return;
      case 'webwrap-file-end': {
        const done = incoming;
        incoming = null;
        // A failed read is reported by the app itself.
        if (!done || done.info.token !== message.token || !message.ok) return;
        // The buffer may be longer than the file: both page scripts read `size` bytes.
        const { info, bytes, at } = done;
        return emit('sharedbufferreceived', {
          additionalData: { type: 'webwrap-file', token: info.token, name: info.name, size: at },
          getBuffer: () => bytes.buffer,
        });
      }
      case 'webwrap-save-buffer': {
        if (message.token === 'download') {
          if (!downloads.length) return send({ type: 'webwrap-save-abort', save: message.save });
          saves.set(message.save, downloads[0].bytes);
          return post(JSON.stringify({ type: 'webwrap-save-commit', token: 'download', save: message.save }));
        }
        let buffer;
        try {
          buffer = new ArrayBuffer(message.size);
        } catch {
          return send({ type: 'webwrap-save-abort', save: message.save });
        }
        saves.set(message.save, buffer);
        return emit('sharedbufferreceived', { additionalData: message, getBuffer: () => buffer });
      }
      case 'webwrap-save-result':
        if (message.token !== 'download') return emit('message', { data: message });
        downloads.shift();
        // Cancelled or failed: the rest go too, so a page cannot open picker after picker.
        if (!message.ok) downloads.length = 0;
        return nextDownload();
      case 'webwrap-save-ack': {
        const resolve = acked;
        acked = null;
        return resolve?.(message.ok);
      }
      default:
        emit('message', { data: message });
    }
  };

  // Posts keep their order, a commit waiting for its bytes to be sent.
  let queue = Promise.resolve();
  const post = (text) => {
    queue = queue
      .then(async () => {
        const message = JSON.parse(text);
        const buffer = message.type === 'webwrap-save-commit' ? saves.get(message.save) : null;
        if (buffer) {
          saves.delete(message.save);
          for (let at = 0; at < buffer.byteLength; at += CHUNK) {
            const ok = await new Promise((resolve) => {
              acked = resolve;
              port.postMessage(buffer.slice(at, at + CHUNK));
            });
            if (!ok) break;
          }
        }
        port.postMessage(text);
      })
      .catch((error) => console.error('webwrap:', error));
  };

  const nextDownload = () => {
    const first = downloads[0];
    if (first) send({ type: 'webwrap-download', size: first.bytes.byteLength, name: first.name });
  };
  /** Ask the app to save `bytes` where the user picks, one download at a time. */
  const download = (bytes, name) => {
    if (!(bytes instanceof ArrayBuffer)) return;
    downloads.push({ bytes, name: String(name || 'download') });
    if (downloads.length === 1) nextDownload();
  };

  window.__webwrapBridge = Object.freeze({
    addEventListener(type, listener) {
      listeners[type]?.push(listener);
    },
    releaseBuffer() {},
    postMessage: post,
    download,
  });
  catchDownloads(download);
  send({ type: 'webwrap-hello' });

  /** Hand each blob: or data: download link's bytes to `deliver` instead. */
  function catchDownloads(deliver) {
    const { HTMLAnchorElement, EventTarget, URL, Blob } = window;
    const fetch = window.fetch.bind(window);
    // The page's blob: URLs and their blobs, read directly: a fetch is subject
    // to the site's Content-Security-Policy, and pages often revoke a URL as
    // soon as click() returns.
    const blobs = new Map();
    const create = URL.createObjectURL;
    const revoke = URL.revokeObjectURL;
    URL.createObjectURL = function (object) {
      const url = create.call(this, object);
      if (object instanceof Blob) blobs.set(url, object);
      return url;
    };
    URL.revokeObjectURL = function (url) {
      blobs.delete(url);
      return revoke.call(this, url);
    };
    const binary = (text) => Uint8Array.from(text, (c) => c.charCodeAt(0)).buffer;
    const read = async (href) => {
      const blob = blobs.get(href);
      if (blob) return blob.arrayBuffer();
      // A link's href is ASCII: anything else is percent-encoded UTF-8.
      const data = /^data:[^,]*?(;base64)?,(.*)$/is.exec(href);
      if (data) return binary(data[1] ? atob(unescape(data[2])) : unescape(data[2]));
      // A blob: URL made elsewhere (a worker).
      return (await fetch(href)).arrayBuffer();
    };
    const caught = (a) => a instanceof HTMLAnchorElement && a.hasAttribute('download') && /^(blob|data):/i.test(a.href);
    const take = (a) => {
      const name = a.download || 'download';
      read(a.href)
        .then((bytes) => deliver(bytes, name))
        .catch((error) => console.error('webwrap: download', error));
    };
    // A link in the page, clicked by the user or by script; in a shadow root too.
    window.addEventListener(
      'click',
      (event) => {
        const a = event.composedPath?.().find((node) => node instanceof HTMLAnchorElement);
        if (a && caught(a)) {
          event.preventDefault();
          take(a);
        }
      },
      true,
    );
    // A link never added to the page, clicked by script: no event reaches the window.
    const anchor = HTMLAnchorElement.prototype;
    const click = anchor.click;
    anchor.click = function () {
      if (this.isConnected || !caught(this)) return click.call(this);
      take(this);
    };
    const dispatch = EventTarget.prototype.dispatchEvent;
    anchor.dispatchEvent = function (event) {
      if (this.isConnected || event?.type !== 'click' || !caught(this)) return dispatch.call(this, event);
      take(this);
      return false;
    };
  }
})();
