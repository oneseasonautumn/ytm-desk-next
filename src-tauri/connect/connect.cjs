'use strict';

const http = require('node:http');
const os = require('node:os');
const { createCipheriv, createDecipheriv, randomBytes } = require('node:crypto');

const privateIp = ip => /^(?:10\.|192\.168\.|172\.(?:1[6-9]|2\d|3[01])\.)/.test(ip || '');
const videoId = /^[\w-]{11}$/;
const pairedActions = new Set(['lyrics-put', 'favorites-sync', 'lyrics-sources', 'lyrics-select', 'lyrics-current', 'lyrics-cache-page', 'lyrics-cache-record', 'discord-phone']);
const actions = new Set(['status', 'play', 'resume', 'pause', 'previous', 'next', 'seek', 'volume-set', 'receive', 'release', 'play-track', 'watch', 'queue', 'queue-play', 'queue-add', 'queue-add-next', 'queue-shuffle', 'queue-repeat', ...pairedActions]);

function encrypt(key, plaintext, aad) {
  const nonce = randomBytes(12);
  const cipher = createCipheriv('aes-256-gcm', key, nonce);
  cipher.setAAD(aad);
  return Buffer.concat([nonce, cipher.update(JSON.stringify(plaintext)), cipher.final(), cipher.getAuthTag()]);
}

function decrypt(key, packet) {
  const cipher = createDecipheriv('aes-256-gcm', key, packet.subarray(0, 12));
  cipher.setAAD(Buffer.from('ytm-connect-v1'));
  cipher.setAuthTag(packet.subarray(-16));
  return JSON.parse(Buffer.concat([cipher.update(packet.subarray(12, -16)), cipher.final()]));
}

async function startConnect(onAction, pairing) {
  const legacyKey = randomBytes(32);
  const seen = new Map();
  let switching = false;
  let revision = 0, lastSignature;
  const listeners = new Set();
  function publish(signature) {
    if (signature === lastSignature) return;
    lastSignature = signature;
    revision = (revision + 1) % 2147483647;
    for (const resolve of [...listeners]) resolve();
  }
  function waitForChange(req, res) {
    if (listeners.size >= 24) {
      return new Promise(resolve => setTimeout(resolve, 250));
    }
    return new Promise(resolve => {
      const done = () => {
        clearTimeout(timer);
        res.removeListener('close', done);
        req.socket?.removeListener('close', done);
        listeners.delete(done);
        resolve();
      };
      const timer = setTimeout(done, 8000);
      listeners.add(done);
      res.once('close', done);
      req.socket?.once('close', done);
    });
  }
  const server = http.createServer(async (req, res) => {
    const reject = status => { res.writeHead(status, { Connection: 'close' }); res.end(); };
    if (!privateIp(String(req.socket.remoteAddress || '').replace(/^::ffff:/, '')) || req.headers.origin || req.method !== 'POST') return reject(404);
    const isPairing = pairing && ['/connect/v2/begin', '/connect/v2/finish'].includes(req.url);
    if (!isPairing && req.url !== '/connect/v1') return reject(404);
    const size = Number(req.headers['content-length']);
    if (!Number.isInteger(size) || size < (isPairing ? 2 : 29) || size > (isPairing || !pairing ? 2048 : 786432)) return reject(400);
    const key = isPairing ? null : pairing ? pairing.getKey(req.headers['x-ytm-peer']) : legacyKey;
    if (!isPairing && !key) return reject(401);
    let packet, request;
    try {
      const chunks = [];
      let received = 0;
      const limit = isPairing || !pairing ? 2048 : 786432;
      for await (const chunk of req) {
        received += chunk.length;
        if (received > limit) return reject(413);
        chunks.push(chunk);
      }
      packet = Buffer.concat(chunks);
      request = isPairing ? JSON.parse(packet) : decrypt(key, packet);
    } catch { return reject(401); }
    if (isPairing) {
      try {
        const address = req.socket.remoteAddress;
        const result = req.url.endsWith('/begin')
          ? pairing.begin(request.commitment, address) : await pairing.complete(request, address);
        res.writeHead(200, { 'Content-Type': 'application/json', 'Cache-Control': 'no-store' });
        res.end(JSON.stringify(result));
      } catch { if (!res.destroyed) reject(403); }
      return;
    }
    const now = Date.now();
    const nonce = packet.subarray(0, 12).toString('hex');
    if (!request || !Number.isFinite(request.time) || Math.abs(now - request.time) > 60000 ||
      seen.has(nonce)) return reject(401);
    for (const [id, expires] of seen) {
      if (expires > now) break;
      seen.delete(id);
    }
    if (seen.size >= 4096) return reject(429);
    seen.set(nonce, now + 120000);
    const reply = value => {
      if (res.destroyed) return;
      res.writeHead(200, { 'Content-Type': 'application/octet-stream', 'Cache-Control': 'no-store' });
      res.end(encrypt(key, value, packet.subarray(0, 12)));
    };
    const { action, id, value, context } = request;
    if (!actions.has(action) || (!pairing && pairedActions.has(action))) return reply({ error: 'Unsupported command' });
    if (['lyrics-put','receive', 'release', 'play-track', 'queue-play', 'queue-add', 'queue-add-next', 'lyrics-sources', 'lyrics-select', 'lyrics-current', 'discord-phone'].includes(action) && (typeof id !== 'string' || !videoId.test(id)))
      return reply({ error: 'Invalid track' });
    if (['seek', 'receive'].includes(action) && (!Number.isInteger(value) || value < 0 || value > 86400000))
      return reply({ error: 'Invalid position' });
    if (action === 'queue-play' && (!Number.isInteger(value) || value < 0 || value > 2000))
      return reply({ error: 'Invalid queue entry' });
    if (action === 'volume-set' && (!Number.isInteger(value) || value < 0 || value > 100))
      return reply({ error: 'Invalid volume' });
    if ((action === 'lyrics-cache-record' || (action === 'lyrics-cache-page' && id !== undefined)) &&
        (typeof id !== 'string' || !/^[a-f0-9]{64}$/.test(id)))
      return reply({ error: 'Invalid cache key' });
    if (action === 'discord-phone' &&
        (!Number.isInteger(value) || value < -1 || value > 86400000 ||
          (value !== -1 && (typeof context !== 'string' || context.length > 700))))
      return reply({ error: 'Invalid phone activity' });
    if (context !== undefined && !(typeof context === 'string' && (
      (['lyrics-put','favorites-sync','receive'].includes(action) && pairing && context.length <= 524288) ||
      (action === 'play-track' && /^[\w-]{2,128}$/.test(context)) ||
      (action === 'lyrics-select' && context.length > 0 && context.length <= 300) ||
      (action === 'discord-phone' && context.length <= 700)
    ))) return reply({ error: 'Invalid playback context' });
    if (action === 'watch') {
      if (!Number.isInteger(value) || value < -1) return reply({ error: 'Invalid revision' });
      if (value === revision) await waitForChange(req, res);
      if (!res.destroyed && !req.socket?.destroyed) {
        try { reply({ ok: true, state: { ...(await onAction('status')), revision } }); }
        catch { reply({ error: 'Playback state unavailable' }); }
      }
      return;
    }
    if (switching && action !== 'status' && action !== 'queue' && !pairedActions.has(action)) return reply({ error: 'Transfer in progress' });
    const startsTrack = ['receive', 'play-track', 'queue-play', 'next', 'previous'].includes(action);
    if (startsTrack) switching = true;
    try { reply({ ok: true, state: await onAction(action, id, value, context) }); }
    catch (error) { reply({ error: String(error.message || error).slice(0, 160) }); }
    finally { if (startsTrack) switching = false; }
  });
  server.requestTimeout = 100000;
  server.headersTimeout = 10000;
  server.keepAliveTimeout = 5000;
  await new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(0, '0.0.0.0', resolve);
  });
  let stopDiscovery;
  try {
    if (pairing) stopDiscovery = await require('./connect-pairing.cjs').advertise(pairing, server.address().port);
  } catch (error) { server.close(); throw error; }
  return {
    publish,
    hasWatchers: () => listeners.size > 0,
    close() { stopDiscovery?.(); server.close(); server.closeAllConnections(); }
  };
}

module.exports = { startConnect };
