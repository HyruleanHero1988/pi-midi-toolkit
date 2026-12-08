#!/usr/bin/env node
/**
 * Thin WebSocket ↔ TCP line-delimited JSON bridge.
 * Lets the browser UI talk to a real jambox-engine `--tcp` control port.
 *
 * Usage:
 *   node bridge.mjs --tcp 127.0.0.1:9911 --ws 8765
 */
import net from "node:net";
import { WebSocketServer } from "ws";

function arg(name, fallback) {
  const i = process.argv.indexOf(name);
  return i >= 0 && process.argv[i + 1] ? process.argv[i + 1] : fallback;
}

const tcpAddr = arg("--tcp", process.env.JAMBOX_TCP || "127.0.0.1:9911");
const wsPort = Number(arg("--ws", process.env.SPIKE_WS_PORT || "8765"));
const [tcpHost, tcpPortRaw] = tcpAddr.split(":");
const tcpPort = Number(tcpPortRaw || 9911);

const wss = new WebSocketServer({ host: "127.0.0.1", port: wsPort });
console.log(`[bridge] ws://127.0.0.1:${wsPort} ↔ tcp://${tcpHost}:${tcpPort}`);

wss.on("connection", (ws) => {
  const sock = net.connect({ host: tcpHost, port: tcpPort });
  let tcpBuf = "";
  let wsBuf = "";

  sock.on("connect", () => {
    console.log("[bridge] engine TCP connected");
  });

  sock.on("data", (chunk) => {
    tcpBuf += chunk.toString();
    let idx;
    while ((idx = tcpBuf.indexOf("\n")) >= 0) {
      const line = tcpBuf.slice(0, idx + 1);
      tcpBuf = tcpBuf.slice(idx + 1);
      if (ws.readyState === 1) ws.send(line);
    }
  });

  sock.on("error", (err) => {
    console.error("[bridge] tcp error:", err.message);
    try {
      ws.close();
    } catch {
      /* ignore */
    }
  });

  sock.on("close", () => {
    try {
      ws.close();
    } catch {
      /* ignore */
    }
  });

  ws.on("message", (data) => {
    wsBuf += data.toString();
    let idx;
    while ((idx = wsBuf.indexOf("\n")) >= 0) {
      const line = wsBuf.slice(0, idx + 1);
      wsBuf = wsBuf.slice(idx + 1);
      sock.write(line);
    }
    if (wsBuf.trim().startsWith("{") && wsBuf.trim().endsWith("}")) {
      sock.write(wsBuf.trim() + "\n");
      wsBuf = "";
    }
  });

  ws.on("close", () => sock.destroy());
});
