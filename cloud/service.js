// The keeper of shared books on Cloudflare. Every book has an object of its own, which sleeps while nobody works and
// is woken by a message. The rules are in room.wasm, built from crates/alif-team; here are only storage and connections.

import { DurableObject } from "cloudflare:workers";
import rules from "./room.wasm";

/// Raised together with what the app expects of the service.
const VERSION = 1;
/// Bytes in one row. A row can hold a little more.
const PIECE = 1500000;
/// A connection that has not said who it is may not send more than this.
const STRANGER = 16 << 10;
const MOST_STRANGERS = 50;

const same = (a, b) => {
  const [x, y] = [a, b].map((text) => new TextEncoder().encode(text ?? ""));
  return x.length > 0 && x.length === y.length && crypto.subtle.timingSafeEqual(x, y);
};

export default {
  async fetch(request, env) {
    const room = new URL(request.url).pathname.slice(1);
    if (!room) return Response.json({ alif: VERSION });
    if (!/^[\w-]{20,80}$/.test(room)) return new Response("not found", { status: 404 });
    if (request.headers.get("Upgrade") !== "websocket") return new Response("not a connection", { status: 426 });
    return env.ROOM.get(env.ROOM.idFromName(room)).fetch(request);
  },
};

export class Room extends DurableObject {
  constructor(ctx, env) {
    super(ctx, env);
    this.sql = ctx.storage.sql;
    this.ready = this.sql.exec("SELECT 1 FROM sqlite_master WHERE name = 'kept'").toArray().length > 0;
    let found = null;
    let all = [];
    const text = (at, len) => new TextDecoder().decode(new Uint8Array(this.rules.memory.buffer, at, len));
    const whole = (rows) => {
      const pieces = rows.map((row) => new Uint8Array(row.value));
      const bytes = new Uint8Array(pieces.reduce((sum, piece) => sum + piece.length, 0));
      pieces.reduce((at, piece) => (bytes.set(piece, at), at + piece.length), 0);
      return bytes;
    };
    const offer = (bytes) => ((found = bytes), bytes ? bytes.length : -1);
    const store = {
      find: (at, len) => {
        const rows = this.ready ? this.sql.exec("SELECT value FROM kept WHERE key = ? ORDER BY piece", text(at, len)).toArray() : [];
        return offer(rows.length ? whole(rows) : null);
      },
      take: (at) => new Uint8Array(this.rules.memory.buffer).set(found, at),
      put: (at, len, from, size) => {
        if (!this.ready) this.sql.exec("CREATE TABLE IF NOT EXISTS kept (key TEXT, piece INTEGER, value BLOB, PRIMARY KEY (key, piece)) WITHOUT ROWID");
        this.ready = true;
        const key = text(at, len);
        const value = new Uint8Array(this.rules.memory.buffer).slice(from, from + size);
        const pieces = Math.max(1, Math.ceil(size / PIECE));
        for (let i = 0; i < pieces; i++) this.sql.exec("INSERT OR REPLACE INTO kept VALUES (?, ?, ?)", key, i, value.slice(i * PIECE, (i + 1) * PIECE));
        this.sql.exec("DELETE FROM kept WHERE key = ? AND piece >= ?", key, pieces);
        return 0;
      },
      list: (at, len) => {
        const start = text(at, len);
        const rows = this.ready ? this.sql.exec("SELECT key, value FROM kept WHERE key >= ? AND key < ? ORDER BY key, piece", start, `${start}\uffff`).toArray() : [];
        const byKey = new Map();
        for (const row of rows) byKey.set(row.key, [...(byKey.get(row.key) ?? []), row]);
        all = [...byKey.values()].map(whole);
        return all.length;
      },
      next: () => offer(all.shift()),
      clear: () => (this.ready && this.sql.exec("DELETE FROM kept"), 0),
    };
    this.rules = new WebAssembly.Instance(rules, { store }).exports;
  }

  /** Gives a text to the rules. */
  give(text) {
    const bytes = new TextEncoder().encode(text);
    const at = this.rules.room_for(bytes.length) >>> 0;
    new Uint8Array(this.rules.memory.buffer).set(bytes, at);
    return [at, bytes.length];
  }

  /** Reads what the rules want done. */
  read(answer) {
    const bits = BigInt.asUintN(64, answer);
    const [at, len] = [Number(bits >> 32n), Number(bits & 0xffffffffn)];
    const text = new TextDecoder().decode(new Uint8Array(this.rules.memory.buffer, at, len));
    this.rules.done_with(at, len);
    const what = JSON.parse(text);
    if (what.error) throw new Error(what.error);
    return what;
  }

  links = (but) => this.ctx.getWebSockets().filter((one) => one !== but && one.readyState === WebSocket.OPEN);
  who = (socket) => socket.deserializeAttachment()?.who ?? null;
  online = (but) => JSON.stringify([...new Set(this.links(but).map(this.who).filter((w) => w !== null))]);

  async fetch(request) {
    const owner = same(request.headers.get("Authorization"), `Bearer ${this.env.OWNER}`);
    // Nobody but the owner makes this service keep anything.
    if (!owner && !this.rules.is_founded()) return new Response("not found", { status: 404 });
    const strangers = this.links().filter((one) => this.who(one) === null);
    if (strangers.length >= MOST_STRANGERS) strangers[0].close(1008, "too many");
    const [theirs, mine] = Object.values(new WebSocketPair());
    this.ctx.acceptWebSocket(mine);
    mine.serializeAttachment({ who: null, owner });
    return new Response(null, { status: 101, webSocket: theirs });
  }

  send({ send, members }, asker) {
    for (const [to, member, text] of send) {
      for (const one of to === "asker" ? [asker] : this.links()) {
        const who = one && this.who(one);
        const meant = to === "asker" || (to === "member" ? who === member : members.includes(who) && !(to === "others" && one === asker));
        if (one && meant) try { one.send(text); } catch { /* it is just closing */ }
      }
    }
  }

  webSocketMessage(socket, message) {
    const { who, owner } = socket.deserializeAttachment();
    if (typeof message !== "string" || (who === null && !owner && message.length > STRANGER)) return socket.close(1009, "too long");
    let what;
    try {
      what = this.ctx.storage.transactionSync(() => this.read(this.rules.hear(who ?? -1, ...this.give(this.online()), ...this.give(message), Date.now(), owner)));
    } catch (e) {
      if (e.message === "not a question") return socket.close(1003, "not a question");
      // Nothing was kept, and the asker comes again later. What the rules had in mind is thrown away with this object.
      console.error(e);
      return this.ctx.abort(String(e));
    }
    socket.serializeAttachment({ who: what.who, owner });
    this.send(what, socket);
    if (what.over) for (const one of this.links()) one.close(1000, "over");
    else if (what.cut !== null) for (const one of this.links()) if (this.who(one) === what.cut) one.close(1000, "removed");
    if (what.over) {
      this.ready = false;
      return this.ctx.storage.deleteAll();
    }
  }

  webSocketClose(socket) {
    try { socket.close(); } catch { /* it is closed already */ }
    const who = this.who(socket);
    if (who === null || !this.ready || this.links(socket).some((one) => this.who(one) === who)) return;
    this.send(this.read(this.rules.who_is_there(...this.give(this.online(socket)))));
  }

  webSocketError(socket) {
    this.webSocketClose(socket);
  }
}
