#!/usr/bin/env node
/** Send one JSON line to a Unix socket and print the reply. */
import net from "node:net";

const sock = process.argv[2];
const payload = process.argv[3] || '{"cmd":"status"}';
if (!sock) {
  console.error("usage: sock.mjs <socket> <json>");
  process.exit(2);
}

const client = net.createConnection(sock);
let buf = "";
client.setTimeout(8000);
client.on("connect", () => {
  client.write(payload.endsWith("\n") ? payload : `${payload}\n`);
});
client.on("data", (chunk) => {
  buf += chunk.toString("utf8");
  if (buf.includes("\n")) {
    process.stdout.write(buf);
    client.end();
  }
});
client.on("timeout", () => {
  console.error("sock timeout");
  process.exit(1);
});
client.on("error", (err) => {
  console.error(String(err.message || err));
  process.exit(1);
});
