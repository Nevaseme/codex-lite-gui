// Serves the app-server fixture mock to the app's durable host over a loopback WebSocket.
// The durable host dials wss://codex-cloud-backend.chatgpt.com/; setup.sh redirects that constant
// to this server, so the durable connection replays the same recorded fixtures as stdio.
// Bind is 127.0.0.1 only, and one mock process serves each connection.
// Usage: node ws-app-server.mjs <port> <codex stand-in>
import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { createServer } from "node:http";
import { createInterface } from "node:readline";

const [port, cli] = [+process.argv[2], process.argv[3]];
const log = (...a) => console.log(new Date().toISOString().slice(11, 23), ...a);

// Minimal RFC 6455 frame codec: the client sends masked text frames, and the mock's JSON answers go
// back as unmasked text. No extensions, so permessage-deflate stays off.
const accept = (key) =>
  createHash("sha1").update(`${key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11`).digest("base64");

function sendText(socket, text) {
  const b = Buffer.from(text, "utf8");
  let head;
  if (b.length < 126) head = Buffer.from([0x81, b.length]);
  else if (b.length < 65536) head = Buffer.from([0x81, 126, b.length >> 8, b.length & 255]);
  else {
    head = Buffer.alloc(10);
    head[0] = 0x81;
    head[1] = 127;
    head.writeUInt32BE(Math.floor(b.length / 2 ** 32), 2);
    head.writeUInt32BE(b.length % 2 ** 32, 6);
  }
  socket.write(Buffer.concat([head, b]));
}

function serve(req, socket) {
  const key = req.headers["sec-websocket-key"];
  if (!key) return void socket.destroy();
  socket.write(
    "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n" +
      `Sec-WebSocket-Accept: ${accept(key)}\r\n\r\n`,
  );
  log("CONNECT", req.url);
  const child = spawn(cli, ["app-server"], { stdio: ["pipe", "pipe", "inherit"] });
  createInterface({ input: child.stdout }).on("line", (l) => socket.writable && sendText(socket, l));
  child.on("exit", () => socket.destroy());

  // Client frames: a text payload may be split across frames; join continuations before dispatch.
  let buf = Buffer.alloc(0);
  let partial = null;
  socket.on("data", (chunk) => {
    buf = Buffer.concat([buf, chunk]);
    for (;;) {
      if (buf.length < 2) return;
      const fin = buf[0] & 0x80;
      const op = buf[0] & 0x0f;
      let len = buf[1] & 0x7f;
      let off = 2;
      if (len === 126) {
        if (buf.length < 4) return;
        len = buf.readUInt16BE(2);
        off = 4;
      } else if (len === 127) {
        if (buf.length < 10) return;
        len = Number(buf.readBigUInt64BE(2));
        off = 10;
      }
      const masked = buf[1] & 0x80;
      const maskOff = off;
      if (masked) off += 4;
      if (buf.length < off + len) return;
      const payload = buf.subarray(off, off + len);
      if (masked) {
        const mask = buf.subarray(maskOff, maskOff + 4);
        for (let i = 0; i < payload.length; i++) payload[i] ^= mask[i & 3];
      }
      buf = buf.subarray(off + len);
      if (op === 8) return void socket.end();
      if (op === 9) {
        socket.write(Buffer.from([0x8a, 0]));
        continue;
      }
      if (op !== 0 && op !== 1) continue;
      partial = Buffer.concat([partial ?? Buffer.alloc(0), payload]);
      if (!fin) continue;
      child.stdin.write(`${partial.toString("utf8")}\n`);
      partial = null;
    }
  });
  socket.on("close", () => child.kill());
}

const server = createServer((req, res) => {
  res.writeHead(426);
  res.end();
});
server.on("upgrade", serve);
server.listen(port, "127.0.0.1", () => log("LISTENING", port));
