'use strict';

const dgram = require('node:dgram');
const http = require('node:http');
const os = require('node:os');
const net = require('node:net');
const {
  createCipheriv,
  createDecipheriv,
  createHash,
  createHmac,
  createPublicKey,
  diffieHellman,
  generateKeyPairSync,
  randomBytes,
} = require('node:crypto');

const DISCOVERY_PORT = 39648;
const privateIp = ip => /^(?:10\.|192\.168\.|172\.(?:1[6-9]|2\d|3[01])\.)/.test(ip || '');
const hash = data => createHash('sha256').update(data).digest();
const derive = (secret, transcript, purpose) =>
  createHmac('sha256', secret).update(purpose).update(transcript).digest();

function validateHostAddress(address) {
  if (typeof address !== 'string') throw Error('Invalid address');
  const idx = address.lastIndexOf(':');
  if (idx <= 0) throw Error('Invalid address');
  const ip = address.slice(0, idx);
  const port = Number(address.slice(idx + 1));
  if (!net.isIPv4(ip) || !privateIp(ip) || !Number.isInteger(port) || port < 1 || port > 65535) {
    throw Error('Host must be a private IPv4 address');
  }
  return { ip, port };
}

function broadcastTargets() {
  const targets = new Set(['255.255.255.255']);
  for (const list of Object.values(os.networkInterfaces())) {
    for (const iface of list || []) {
      if (iface.family !== 'IPv4' || iface.internal || !iface.netmask) continue;
      const addrParts = iface.address.split('.').map(Number);
      const maskParts = iface.netmask.split('.').map(Number);
      if (addrParts.length === 4 && maskParts.length === 4) {
        const bcast = addrParts.map((a, i) => (a | (~maskParts[i] & 255))).join('.');
        targets.add(bcast);
      }
    }
  }
  return [...targets];
}

async function discover(selfHostId = '', timeoutMs = 1400) {
  const nonce = randomBytes(16).toString('hex');
  const query = Buffer.from(`ytm-connect:${nonce}`, 'ascii');
  const hosts = new Map();
  const socket = dgram.createSocket({ type: 'udp4', reuseAddr: true });

  const sendBurst = () => {
    for (const target of broadcastTargets()) {
      try { socket.send(query, DISCOVERY_PORT, target, () => {}); } catch {}
    }
  };

  try {
    await new Promise((resolve, reject) => {
      const onErr = err => reject(err);
      socket.once('error', onErr);
      socket.bind(0, '0.0.0.0', () => {
        socket.off('error', onErr);
        try {
          socket.setBroadcast(true);
          sendBurst();
        } catch {}
        resolve();
      });
    });
  } catch (err) {
    try { socket.close(); } catch {}
    throw err;
  }
  socket.on('error', () => {});

  const retryTimers = [];
  if (timeoutMs >= 700) {
    retryTimers.push(setTimeout(sendBurst, 320));
  }
  if (timeoutMs >= 1100) {
    retryTimers.push(setTimeout(sendBurst, 720));
  }

  socket.on('message', (packet, source) => {
    if (!privateIp(source.address) || packet.length > 1024) return;
    let item;
    try {
      item = JSON.parse(packet.toString('utf8'));
    } catch {
      return;
    }
    const id = item && typeof item.id === 'string' ? item.id : '';
    const port = Number(item && item.port);
    if (
      !item ||
      item.nonce !== nonce ||
      !Number.isInteger(port) ||
      port < 1 ||
      port > 65535 ||
      !/^[0-9a-f]{32}$/.test(id) ||
      (selfHostId && id === selfHostId)
    ) {
      return;
    }
    hosts.set(id, {
      id,
      name: String(item.name || 'YTM Desk').replace(/[\x00-\x1f\x7f]/g, '').slice(0, 80),
      address: `${source.address}:${port}`,
      pairing: Boolean(item.pairing),
      kind: item.kind === 'phone' ? 'phone' : 'desktop',
    });
  });

  await new Promise(resolve => setTimeout(resolve, timeoutMs));
  for (const t of retryTimers) clearTimeout(t);
  try {
    socket.close();
  } catch {}
  return [...hosts.values()];
}

function post(address, path, body, timeoutMs, peer = null, maxBytes = 131072) {
  const { ip, port } = validateHostAddress(address);
  return new Promise((resolve, reject) => {
    let settled = false;
    const finishOk = val => {
      if (settled) return;
      settled = true;
      resolve(val);
    };
    const finishErr = err => {
      if (settled) return;
      settled = true;
      reject(err);
    };
    const headers = {
      Connection: 'close',
      'Content-Type': peer ? 'application/octet-stream' : 'application/json',
      'Content-Length': body.length,
    };
    if (peer) headers['X-YTM-Peer'] = peer;
    const req = http.request(
      { host: ip, port, path, method: 'POST', headers, timeout: timeoutMs },
      res => {
        const chunks = [];
        let total = 0;
        res.on('data', chunk => {
          total += chunk.length;
          if (total > maxBytes) {
            req.destroy();
            finishErr(Error('Response too large'));
            return;
          }
          chunks.push(chunk);
        });
        res.on('error', finishErr);
        res.on('aborted', () => finishErr(Error('Remote device closed connection unexpectedly')));
        res.on('close', () => {
          if (!res.complete) finishErr(Error('Remote response truncated'));
        });
        res.on('end', () => {
          if (res.statusCode !== 200) {
            const err = Error(`HTTP ${res.statusCode}`);
            err.status = res.statusCode;
            finishErr(err);
            return;
          }
          finishOk(Buffer.concat(chunks));
        });
      }
    );
    req.on('timeout', () => {
      req.destroy(Error('Remote device request timed out'));
    });
    req.on('error', finishErr);
    req.write(body);
    req.end();
  });
}

async function pair(host, localName, onCode) {
  const { publicKey, privateKey } = generateKeyPairSync('ec', { namedCurve: 'prime256v1' });
  const clientDer = publicKey.export({ type: 'spki', format: 'der' });
  const salt = randomBytes(16);
  const commitment = hash(Buffer.concat([clientDer, salt])).toString('hex');

  const beginBuf = await post(
    host.address,
    '/connect/v2/begin',
    Buffer.from(JSON.stringify({ commitment })),
    5000
  );
  const begin = JSON.parse(beginBuf.toString('utf8'));
  if (!begin || typeof begin.id !== 'string' || !/^[0-9a-f]{32}$/.test(begin.id) || begin.host !== host.id) {
    throw Error('Invalid pairing session');
  }
  if (typeof begin.publicKey !== 'string' || !/^[0-9a-f]{182}$/.test(begin.publicKey)) {
    throw Error('Invalid host public key');
  }
  const remoteDer = Buffer.from(begin.publicKey, 'hex');
  const remoteKey = createPublicKey({ key: remoteDer, format: 'der', type: 'spki' });
  const shared = diffieHellman({ privateKey, publicKey: remoteKey });
  const transcript = Buffer.concat([Buffer.from(begin.id + host.id, 'hex'), clientDer, salt, remoteDer]);
  const secret = derive(shared, transcript, 'ytm-connect-key-v2');
  const code = String(derive(shared, transcript, 'ytm-connect-code-v2').readUInt32BE() % 1000000).padStart(6, '0');
  if (typeof onCode === 'function') onCode(code);

  const finishBody = Buffer.from(
    JSON.stringify({
      id: begin.id,
      publicKey: clientDer.toString('hex'),
      salt: salt.toString('hex'),
      name: String(localName || os.hostname()).slice(0, 80),
    })
  );
  const finishBuf = await post(host.address, '/connect/v2/finish', finishBody, 90000);
  const reply = JSON.parse(finishBuf.toString('utf8'));
  const peer = hash(secret).subarray(0, 16).toString('hex');
  if (!reply || reply.id !== peer) throw Error('Pairing verification failed');
  return {
    hostId: host.id,
    peer,
    key: secret.toString('hex'),
  };
}

async function command(host, binding, action, id = undefined, value = undefined, context = undefined) {
  if (!binding || binding.hostId !== host.id) throw Error('Mismatched binding');
  const key = Buffer.from(binding.key, 'hex');
  const payload = { action, time: Date.now() };
  if (id !== undefined && id !== null) payload.id = id;
  if (value !== undefined && value !== null) payload.value = value;
  if (context !== undefined && context !== null) payload.context = context;

  const nonce = randomBytes(12);
  const cipher = createCipheriv('aes-256-gcm', key, nonce);
  cipher.setAAD(Buffer.from('ytm-connect-v1'));
  const packet = Buffer.concat([nonce, cipher.update(JSON.stringify(payload)), cipher.final(), cipher.getAuthTag()]);

  const timeoutMs = action === 'status' || action === 'queue' ? 8000 : 35000;
  const maxBytes = action === 'lyrics-current' ? 6_100_000 : action === 'queue' ? 2097152 : 262144;
  const raw = await post(host.address, '/connect/v1', packet, timeoutMs, binding.peer, maxBytes);
  if (raw.length < 29) throw Error('Invalid remote response');

  const resNonce = raw.subarray(0, 12);
  const decipher = createDecipheriv('aes-256-gcm', key, resNonce);
  decipher.setAAD(nonce);
  decipher.setAuthTag(raw.subarray(-16));
  const json = JSON.parse(Buffer.concat([decipher.update(raw.subarray(12, -16)), decipher.final()]).toString('utf8'));
  if (!json.ok) throw Error(json.error || 'Remote action failed');
  return json.state || {};
}

module.exports = { discover, pair, command, validateHostAddress };
