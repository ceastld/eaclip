import { test } from 'node:test'
import assert from 'node:assert/strict'
import { generateKeyPairSync, randomBytes, sign } from 'node:crypto'
import { once } from 'node:events'
import { path, service, authorize } from './server.mjs'

const time = Math.floor(Date.now() / 1000)
const pair = generateKeyPairSync('rsa', { modulusLength: 2048 })
const keys = [{ ...pair.publicKey.export({ format: 'jwk' }), kid: 'test' }]
const encode = x => Buffer.from(JSON.stringify(x)).toString('base64url')
function token(extra) {
  const jwt = encode({alg: 'RS256', kid: 'test'}) + '.' + encode({
    iss: 'https://account.alinko.cc', aud: ['dd938c2f1425d2f23fab'], owner: 'alinko',
    sub: 'test-1', iat: time, exp: time + 3600, tokenType: 'access-token', ...extra
  })
  return 'Bearer ' + jwt + '.' + sign('RSA-SHA256', Buffer.from(jwt), pair.privateKey).toString('base64url')
}

test('authorization binds the issuer, audience, account, signature and validity', () => {
  for (const bad of [{iss: 'other'}, {aud: ['other']}, {azp: 'other'}, {tokenType: 'id-token'},
    {owner: 'other'}, {sub: ''}, {nbf: time+3600}, {exp: time-1}]) {
    assert.throws(() => authorize(token(bad), keys, time))
  }
  assert.throws(() => authorize(token() + 'extra', keys, time))
})

const random = () => randomBytes(32).toString('base64url')
const device = () => ({key: random(), session: random(), version: '', boxes: {}})
test('join, encrypted presence, isolation, session ownership, long poll and departure', async t => {
  const app = service(async () => keys, 2000, 200)
  app.listen(0, '127.0.0.1')
  await once(app, 'listening')
  t.after(() => { app.closeAllConnections(); app.close() })
  const post = (data, auth = token()) => fetch('http://127.0.0.1:' + app.address().port + path,
    {method: 'POST', headers: {'Content-Type':'application/json', Authorization:auth}, body:JSON.stringify(data)})
  const a = device(), b = device()
  assert.equal((await post(a, '')).status, 401)
  assert.equal((await post({...a, text:'not a device profile'})).status, 400)
  const start = await (await post(a)).json()
  assert.deepEqual(start.peers, [])
  assert.equal((await post({...a, session:random()})).status, 403)
  const waiting = post({...a, version:start.version})
  const other = await (await post(device(), token({sub:'test-2'}))).json()
  assert.deepEqual(other.peers, [])
  b.boxes[a.key] = random()
  const joined = await (await post(b)).json()
  assert.deepEqual(joined.peers, [{key:a.key, box:null}])
  const update = await (await waiting).json()
  assert.deepEqual(update.peers, [{key:b.key, box:b.boxes[a.key]}])
  assert.equal(JSON.stringify(update).includes(b.session), false)
  const left = await (await post({...a, version:update.version})).json()
  assert.deepEqual(left.peers, [])
})
