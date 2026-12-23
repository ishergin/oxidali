const MAX_PORT = 65535
const MAX_LABEL = 63

function validAuthority(authority: string): boolean {
  const match = /^(\[[\da-fA-F:.]+\]|[a-zA-Z0-9.-]+)(?::(\d+))?$/.exec(authority)
  if (!match) return false
  const [, host, port] = match
  if (port != null && (Number(port) < 1 || Number(port) > MAX_PORT)) return false
  if (host.startsWith('[')) return URL.canParse(`http://${host}/`)
  return host.replace(/\.$/, '').split('.').every((part) =>
    part.length > 0 && part.length <= MAX_LABEL && !part.startsWith('-') && !part.endsWith('-'),
  )
}

export function urlProblem(url: string, maxBytes: number): string | null {
  const scheme = /^https?:\/\//.exec(url)
  if (!scheme) return 'Must start with http:// or https://'
  const size = new TextEncoder().encode(url).length
  if (size > maxBytes) return `Too long: ${size} of ${maxBytes} bytes`
  if (/[\s\x00-\x1f\x7f#\\]/.test(url)) return 'Remove spaces, control characters, backslashes and fragments.'
  const authority = url.slice(scheme[0].length).split(/[/?]/, 1)[0]
  if (!validAuthority(authority)) return 'Enter a server name or IP address with an optional port.'
  return null
}
