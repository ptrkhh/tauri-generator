// WebView2's chrome.webview, as far as photopea.js and generic.js use it,
// over Android's injected __webwrap object (Files.kt). Runs first in every
// trusted main frame. Bytes cross as ArrayBuffer chunks, each acknowledged:
// a file arrives as one "sharedbufferreceived", and a save buffer the page
// filled is sent back when the page commits it. A buffer too large for the
// page's memory is reported (webwrap-file-abort, webwrap-save-abort), so the
// app never waits for an answer that cannot come.
(() => {
  const port = window.__webwrap;
  if (!port || window.top !== window) return;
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
        let buffer;
        try {
          buffer = new ArrayBuffer(message.size);
        } catch {
          return send({ type: 'webwrap-save-abort', save: message.save });
        }
        saves.set(message.save, buffer);
        return emit('sharedbufferreceived', { additionalData: message, getBuffer: () => buffer });
      }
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
  window.__webwrapBridge = Object.freeze({
    addEventListener(type, listener) {
      listeners[type]?.push(listener);
    },
    releaseBuffer() {},
    postMessage(text) {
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
    },
  });
  send({ type: 'webwrap-hello' });
})();
