// In-memory, account-scoped discovery only. The opaque envelopes contain
// connection metadata encrypted separately for each online device.
import { createHash, createPublicKey, randomUUID, verify } from 'node:crypto'
import { createServer } from 'node:http'
import { pathToFileURL } from 'node:url'

const issuer = 'https://account.alinko.cc'
const client = 'dd938c2f1425d2f23fab'
export const path = '/betterclip/v1/devices'
const now = () => Math.floor(Date.now() / 1000)
const reject = () => { throw new Error('Invalid request') }

let cached
export async function keys() {
  if (!cached || cached.until < now()) {
    const promise = fetch(issuer + '/.well-known/jwks', {
      redirect: 'error', signal: AbortSignal.timeout(6000)
    }).then(async response => {
      if (!response.ok) throw new Error()
      const { keys } = await response.json()
      if (!Array.isArray(keys) || !keys.length) throw new Error()
      return keys
    })
    cached = { promise, until: now() + 300 }
    promise.catch(() => { if (cached?.promise === promise) cached.until = now() + 10 })
  }
  return cached.promise
}

export function authorize(header, jwks, time) {
  const parts = /^Bearer ([\w-]+)\.([\w-]+)\.([\w-]+)$/.exec(header)
  if (!parts) reject()
  const decode = s => JSON.parse(Buffer.from(s, 'base64url'))
  const h = decode(parts[1])
  if (h.alg !== 'RS256' || !h.kid || h.crit !== undefined) reject()
  const matches = jwks.filter(k => k.kid === h.kid && k.kty === 'RSA' &&
    (!k.use || k.use === 'sig') && (!k.alg || k.alg === 'RS256'))
  if (matches.length !== 1 || !verify('RSA-SHA256', Buffer.from(parts[1] + '.' + parts[2]),
    createPublicKey({ key: matches[0], format: 'jwk' }), Buffer.from(parts[3], 'base64url'))) reject()
  const c = decode(parts[2])
  const aud = Array.isArray(c.aud) && c.aud.length === 1 ? c.aud[0] : c.aud
  if (c.iss !== issuer || aud !== client || (c.azp !== undefined && c.azp !== client) ||
      c.owner !== 'alinko' || c.tokenType !== 'access-token' ||
      typeof c.sub !== 'string' || !/^[!-~]{1,255}$/.test(c.sub) ||
      !Number.isSafeInteger(c.exp) || !Number.isSafeInteger(c.iat) ||
      c.exp <= time + 10 || c.iat > time + 60 || c.iat >= c.exp ||
      (c.nbf !== undefined && (!Number.isSafeInteger(c.nbf) || c.nbf > time + 60))) reject()
  return { room: digest(c.sub), expires: c.exp }
}

const digest = value => createHash('sha256').update(value).digest('hex')
const validKey = k => typeof k === 'string' && /^[\w-]{43}$/.test(k) &&
  Buffer.from(k, 'base64url').toString('base64url') === k

export function service(getKeys = keys, waitMs = 90000, graceMs = 8000) {
  const rooms = new Map()
  function changed(room) {
    room.version = randomUUID()
    for (const device of room.devices.values()) device.pending?.()
  }
  const server = createServer({ requestTimeout: 10000, headersTimeout: 8000 }, async (req, res) => {
    const reply = (code, value = {}) => {
      if (res.destroyed || res.writableEnded) return
      res.writeHead(code, { 'Content-Type': 'application/json', 'Cache-Control': 'no-store' })
      res.end(JSON.stringify(value))
    }
    if (req.method !== 'POST' || req.url !== path) return reply(404)
    if (!req.headers.authorization) return reply(401)
    if (req.headers['content-type'] !== 'application/json') return reply(415)
    let payload = ''
    try {
      for await (const chunk of req) {
        if (payload.length + chunk.length > 24576) return reply(413)
        payload += chunk.toString()
      }
    } catch { return reply(400) }
    let jwks, grant
    try { jwks = await getKeys() } catch { return reply(503) }
    try { grant = authorize(req.headers.authorization, jwks, now()) } catch { return reply(401) }
    if (res.destroyed) return
    let data
    try { data = JSON.parse(payload) } catch { return reply(400) }
    const { key, session, version, boxes } = data ?? {}
    if (!validKey(key) || !validKey(session) || typeof version !== 'string' || version.length > 36 ||
        !boxes || typeof boxes !== 'object' || Array.isArray(boxes) || Object.keys(boxes).length > 15 ||
        Object.entries(boxes).some(([k, v]) => !validKey(k) || typeof v !== 'string' || !/^[\w-]{38,1500}$/.test(v)) ||
        Object.keys(data).length !== 4) return reply(400)
    const room = rooms.get(grant.room) ?? { devices: new Map() }
    const old = room.devices.get(key)
    if (old && old.owner !== digest(session)) return reply(403)
    if (!old && room.devices.size >= 16) return reply(429)
    const device = old ?? { owner: digest(session) }
    old?.pending?.()
    clearTimeout(device.remove)
    rooms.set(grant.room, room)
    room.devices.set(key, device)
    const dirty = !old || JSON.stringify(boxes) !== JSON.stringify(device.boxes)
    device.boxes = boxes
    if (dirty) changed(room)

    const finish = () => {
      if (device.pending !== finish) return
      clearTimeout(timer)
      device.pending = null
      device.remove = setTimeout(() => {
        room.devices.delete(key)
        if (room.devices.size) changed(room)
        else rooms.delete(grant.room)
      }, graceMs)
      device.remove.unref()
      const peers = []
      for (const [other, peer] of room.devices) {
        if (other !== key) peers.push({ key: other, box: peer.boxes[key] ?? null })
      }
      reply(200, { version: room.version, peers })
    }
    const timer = setTimeout(finish, Math.min(waitMs, (grant.expires - now() - 5) * 1000))
    device.pending = finish
    res.once('close', finish)
    if (version !== room.version) finish()
  })
  return server
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  service().listen(Number(process.env.PORT || 19436), '127.0.0.1')
}
