import assert from 'node:assert/strict'
import test from 'node:test'

import { urlProblem } from '../src/screens/firmware-url.js'

test('only http and https are offered to the controller', () => {
  assert.equal(urlProblem('ftp://h/x.bin', 96), 'Must start with http:// or https://')
  assert.equal(urlProblem('http://h/x.bin', 96), null)
})

test('the limit counts bytes, as the server does, not characters', () => {
  const ascii = `http://h/${'a'.repeat(87)}`
  assert.equal(ascii.length, 96)
  assert.equal(urlProblem(ascii, 96), null)
  const cyrillic = `http://h/${'я'.repeat(44)}`
  assert.ok(cyrillic.length <= 96, 'fits the limit in characters')
  assert.equal(urlProblem(cyrillic, 96), 'Too long: 97 of 96 bytes')
})

test('only a usable server and request path can start an update', () => {
  for (const url of [
    'http://', 'http:///x', 'https://:80/x', 'http://h:0/x', 'http://h:65536/x',
    'http://h:/x', 'http://h:+8/x', 'http://user@host/x', 'http://h/line\nbreak',
    'http://h/a b', 'http://h/x#fragment', 'http://h/\u0000', 'http://h\\x',
    'http://[broken]/x', 'http://a..b/x',
  ]) {
    assert.ok(urlProblem(url, 96), url)
  }
  for (const url of ['http://h', 'https://h:8443/a%20b?x=42', 'http://[::1]:9000/fw', 'http://h?bin']) {
    assert.equal(urlProblem(url, 96), null, url)
  }
})
