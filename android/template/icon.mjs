// Writes icons/icon.png, the template's placeholder icon: a 256x256 RGBA
// PNG (Tauri requires RGBA). The generator replaces every launcher PNG.
import fs from 'node:fs';
import zlib from 'node:zlib';

const SIZE = 256;
const chunk = (type, data) => {
  const length = Buffer.alloc(4);
  length.writeUInt32BE(data.length);
  const body = Buffer.concat([Buffer.from(type), data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(zlib.crc32(body));
  return Buffer.concat([length, body, crc]);
};
const header = Buffer.alloc(13);
header.writeUInt32BE(SIZE, 0);
header.writeUInt32BE(SIZE, 4);
header.set([8, 6, 0, 0, 0], 8); // 8-bit RGBA
const row = Buffer.concat([Buffer.from([0]), Buffer.alloc(SIZE * 4, Buffer.from([0x25, 0x63, 0xeb, 0xff]))]);
const png = Buffer.concat([
  Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
  chunk('IHDR', header),
  chunk('IDAT', zlib.deflateSync(Buffer.concat(Array(SIZE).fill(row)))),
  chunk('IEND', Buffer.alloc(0)),
]);
fs.mkdirSync(new URL('icons/', import.meta.url), { recursive: true });
fs.writeFileSync(new URL('icons/icon.png', import.meta.url), png);
