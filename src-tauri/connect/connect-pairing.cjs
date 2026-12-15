'use strict';

const dgram = require('node:dgram');
const os = require('node:os');
const { createHash, createHmac, createPublicKey, diffieHellman, generateKeyPairSync, randomBytes, randomInt } = require('node:crypto');
const port = 39648;
const privateIp = ip => /^(?:10\.|192\.168\.|172\.(?:1[6-9]|2\d|3[01])\.)/.test(String(ip || '').replace(/^::ffff:/, ''));
const hash = data => createHash('sha256').update(data).digest();
const derive = (secret, transcript, purpose) => createHmac('sha256', secret).update(purpose).update(transcript).digest();

function createPairing(record, save, confirm, onResult = () => {}) {
  let activeUntil = 0, activePin = null, pending;
  const getKey = id => {
    const peer = record.peers.find(item => item.id === id);
    return peer ? Buffer.from(peer.key, 'hex') : null;
  };
  function begin(commitment, address) {
    const now = Date.now();
    if (now >= activeUntil || (pending && pending.until > now)) throw Error('Pairing unavailable');
    if (typeof commitment !== 'string' || !/^[a-f0-9]{64}$/.test(commitment)) throw Error('Invalid commitment');
    const { publicKey, privateKey } = generateKeyPairSync('ec', { namedCurve: 'prime256v1' });
    const publicDer = publicKey.export({ type: 'spki', format: 'der' });
    const id = randomBytes(16).toString('hex');
    pending = { address, commitment, privateKey, publicDer, id, until: Math.min(activeUntil, now + 10000) };
    return { id, host: record.id, publicKey: publicDer.toString('hex') };
  }
  async function complete({ id, publicKey, salt, name, pin }, address) {
    const current = pending;
    if (!current || current.confirming || current.address !== address || id !== current.id ||
        current.until <= Date.now() || Date.now() >= activeUntil) throw Error('Pairing expired');
    if (typeof publicKey !== 'string' || !/^[a-f0-9]{182}$/.test(publicKey) ||
        typeof salt !== 'string' || !/^[a-f0-9]{32}$/.test(salt)) throw Error('Invalid key');
    const clientDer = Buffer.from(publicKey, 'hex'), saltBytes = Buffer.from(salt, 'hex');
    if (hash(Buffer.concat([clientDer, saltBytes])).toString('hex') !== current.commitment) throw Error('Commitment mismatch');
    const clientKey = createPublicKey({ key: clientDer, format: 'der', type: 'spki' });
    if (clientKey.asymmetricKeyType !== 'ec' || clientKey.asymmetricKeyDetails.namedCurve !== 'prime256v1') throw Error('Invalid curve');
    const secret = diffieHellman({ privateKey: current.privateKey, publicKey: clientKey });
    const transcript = Buffer.concat([Buffer.from(id + record.id, 'hex'), clientDer, saltBytes, current.publicDer]);
    const key = derive(secret, transcript, 'ytm-connect-key-v2');
    const code = String(derive(secret, transcript, 'ytm-connect-code-v2').readUInt32BE() % 1000000).padStart(6, '0');
    const peer = { id: hash(key).subarray(0, 16).toString('hex'), key: key.toString('hex'),
      name: typeof name === 'string' ? name.replace(/[\x00-\x1f\x7f]/g, '').slice(0, 50) : '' };
    current.confirming = true;
    current.until = activeUntil;
    let saved = false;
    try {
      const cleanPin = typeof pin === 'string' ? pin.trim() : '';
      const approved = cleanPin
        ? (Boolean(activePin) && cleanPin === activePin)
        : await confirm(code, peer.name);
      if (!approved || pending !== current || Date.now() >= activeUntil) throw Error('Pairing declined');
      const next = [...record.peers.filter(item => item.id !== peer.id), peer];
      if (next.length > 8) throw Error('Device limit reached');
      save({ ...record, peers: next });
      record.peers = next;
      activeUntil = 0;
      activePin = null;
      saved = true;
      return { id: peer.id };
    } finally {
      if (pending === current) {
        pending = null;
        onResult(saved);
      }
    }
  }
  return {
    getKey, begin, complete,
    open() {
      const durationMs = 90000;
      activeUntil = Date.now() + durationMs;
      activePin = String(randomInt(0, 1000000)).padStart(6, '0');
      pending = null;
      return durationMs;
    },
    close() { activeUntil = 0; activePin = null; pending = null; },
    get pin() { return Date.now() < activeUntil ? activePin : null; },
    get available() { return Date.now() < activeUntil; },
    get hostId() { return record.id; },
    get names() { return record.peers.map(peer => peer.name || 'Android'); },
    clear() { save({ ...record, peers: [] }); record.peers = []; this.close(); }
  };
}

async function advertise(pairing, httpPort) {
  const socket = dgram.createSocket({ type: 'udp4', reuseAddr: true });
  socket.on('message', (packet, source) => {
    if (!privateIp(source.address) || packet.length !== 44) return;
    const query = packet.toString('ascii');
    if (!/^ytm-connect:[a-f0-9]{32}$/.test(query)) return;
    const message = Buffer.from(JSON.stringify({ nonce: query.slice(12), id: pairing.hostId,
      name: os.hostname().slice(0, 48), port: httpPort, pairing: pairing.available, kind: 'desktop' }));
    socket.send(message, source.port, source.address, () => {});
  });
  await new Promise((resolve, reject) => {
    socket.once('error', reject);
    socket.bind(port, '0.0.0.0', resolve);
  });
  socket.on('error', () => {});
  return () => socket.close();
}

module.exports = { createPairing, advertise };

