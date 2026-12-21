import assert from 'node:assert/strict'
import test from 'node:test'

import { createLatestRequestGate, refreshAfterWrite, runLatestRequest } from '../src/latest-request.js'

test('a write with an authoritative response never waits for another GET', async () => {
  const saved = { enabled: true }
  let shown = { enabled: false }
  let reads = 0
  const reload = async () => { reads++ }
  const publish = (value: typeof saved) => { shown = value }
  await refreshAfterWrite(saved, publish, reload)
  assert.equal(shown, saved)
  assert.equal(reads, 0)
  await refreshAfterWrite(undefined, publish, reload)
  assert.equal(reads, 1)
})

function deferred<T>() {
  let resolve!: (value: T) => void
  const promise = new Promise<T>((done) => {
    resolve = done
  })
  return { promise, resolve }
}

test('an older response cannot overwrite the newest request', async () => {
  const gate = createLatestRequestGate()
  const first = deferred<string>()
  const second = deferred<string>()
  const accepted: string[] = []
  const failures: unknown[] = []

  const firstRun = runLatestRequest(gate, () => first.promise, accepted.push.bind(accepted), failures.push.bind(failures))
  const secondRun = runLatestRequest(gate, () => second.promise, accepted.push.bind(accepted), failures.push.bind(failures))
  second.resolve('new')
  await secondRun
  first.resolve('old')
  await firstRun

  assert.deepEqual(accepted, ['new'])
  assert.deepEqual(failures, [])
})

test('invalidating a request suppresses its completion', async () => {
  const gate = createLatestRequestGate()
  const pending = deferred<string>()
  const accepted: string[] = []
  const failures: unknown[] = []
  const run = runLatestRequest(gate, () => pending.promise, accepted.push.bind(accepted), failures.push.bind(failures))

  gate.invalidate()
  pending.resolve('stale')
  await run

  assert.deepEqual(accepted, [])
  assert.deepEqual(failures, [])
})

test('a request a newer one superseded settles only once the newest has landed', async () => {
  const gate = createLatestRequestGate()
  const first = deferred<string>()
  const second = deferred<string>()
  const accepted: string[] = []
  const ignore = () => {}

  const firstRun = runLatestRequest(gate, () => first.promise, accepted.push.bind(accepted), ignore)
  const secondRun = runLatestRequest(gate, () => second.promise, accepted.push.bind(accepted), ignore)
  first.resolve('old')
  let firstSettled = false
  void firstRun.then(() => {
    firstSettled = true
  })
  await new Promise((done) => setTimeout(done, 0))
  assert.equal(firstSettled, false, 'the superseded reload resolved before fresh data')

  second.resolve('new')
  await firstRun
  await secondRun
  assert.deepEqual(accepted, ['new'])
})

test('periodic reads leave a slow request current until it settles', async () => {
  const gate = createLatestRequestGate()
  const slow = deferred<string>()
  const accepted: string[] = []
  const read = (value: Promise<string>) =>
    runLatestRequest(gate, () => value, (v) => accepted.push(v), (e) => assert.fail(String(e)), 'periodic')
  const pending = read(slow.promise)
  const tick = read(Promise.resolve('unwanted'))
  slow.resolve('slow')
  await Promise.all([pending, tick])
  await read(Promise.resolve('next'))
  assert.deepEqual(accepted, ['slow', 'next'])
})

test('a burst of live events during a slow read schedules one follow-up', async () => {
  const gate = createLatestRequestGate()
  const slow = deferred<string>()
  const accepted: string[] = []
  const accept = (v: string) => accepted.push(v)
  const reject = (e: unknown) => assert.fail(String(e))
  let calls = 0
  const event = () => runLatestRequest(gate, async () => String(++calls), accept, reject, 'event')
  const first = runLatestRequest(gate, () => slow.promise, accept, reject)
  const burst = [event(), event(), event()]
  assert.equal(calls, 0)
  slow.resolve('initial')
  await Promise.all([first, ...burst])
  assert.deepEqual(accepted, ['initial', '1'])
  assert.equal(calls, 1)
})

test('a screen change cancels the deferred live refresh', async () => {
  const gate = createLatestRequestGate()
  const slow = deferred<string>()
  const ignore = () => {}
  const first = runLatestRequest(gate, () => slow.promise, ignore, ignore)
  let started = false
  const refresh = runLatestRequest(gate, async () => { started = true }, ignore, ignore, 'event')
  gate.invalidate()
  slow.resolve('old')
  await Promise.all([first, refresh])
  assert.equal(started, false)
})

test('a failed re-read keeps the saved DTO and a stale poll cannot hide the failure', async () => {
  const gate = createLatestRequestGate()
  const slow = deferred<string>()
  let shown = 'initial'
  const accept = (value: string) => { shown = value }
  const ignore = () => {}
  const poll = runLatestRequest(gate, () => slow.promise, accept, ignore, 'periodic')
  gate.invalidate()
  accept('saved')
  const timeout = async () => { throw new Error('timeout') }
  await runLatestRequest(gate, timeout, accept, ignore)
  slow.resolve('before save')
  await poll
  assert.equal(shown, 'saved')
  assert.equal(gate.failed(), true)
  await runLatestRequest(gate, async () => 'current', accept, ignore, 'periodic')
  assert.equal(gate.failed(), false)
  assert.equal(shown, 'current')
})

test('a deferred live refresh checks tab visibility when the previous read settles', async () => {
  const gate = createLatestRequestGate()
  const slow = deferred<string>()
  let visible = true
  const accepted: string[] = []
  const accept = (value: string) => accepted.push(value)
  const fail = (error: unknown) => assert.fail(String(error))
  const pending = runLatestRequest(gate, () => slow.promise, accept, fail)
  let calls = 0
  const read = async () => String(++calls)
  const refresh = runLatestRequest(gate, read, accept, fail, 'event', () => visible)
  visible = false
  slow.resolve('initial')
  await Promise.all([pending, refresh])
  assert.equal(calls, 0)
  visible = true
  await runLatestRequest(gate, read, accept, fail)
  assert.deepEqual(accepted, ['initial', '1'])
})

test('replacing or invalidating a request does not leave polling blocked', async () => {
  const gate = createLatestRequestGate()
  const first = deferred<string>()
  const accepted: string[] = []
  const read = (value: Promise<string>, kind: 'explicit' | 'periodic') =>
    runLatestRequest(gate, () => value, (v) => accepted.push(v), (e) => assert.fail(String(e)), kind)
  const pending = read(first.promise, 'periodic')
  await read(Promise.resolve('explicit'), 'explicit')
  await read(Promise.resolve('fresh'), 'periodic')
  gate.invalidate()
  first.resolve('obsolete')
  await pending
  assert.deepEqual(accepted, ['explicit', 'fresh'])
})
