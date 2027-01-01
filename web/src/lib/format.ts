/** Three digits are enough to compare. */
function short(n: number): string {
  const a = Math.abs(n)
  if (a >= 100 || Number.isInteger(n)) return Math.round(n).toLocaleString('en-GB')
  return String(Number(n.toPrecision(a < 1 ? 2 : 3)))
}

export function size(n: number): string {
  const units = ['B', 'KB', 'MB', 'GB', 'TB']
  let i = 0
  while (Math.abs(n) >= 1024 && i < units.length - 1) {
    n /= 1024
    i++
  }
  return `${short(n)} ${units[i]}`
}

/** Compact length of time: 45s, 12m, 3h 5m, 4d. */
export function duration(seconds: number): string {
  const s = Math.max(0, Math.round(seconds))
  if (s < 60) return `${s}s`
  const m = Math.floor(s / 60)
  if (m < 60) return s % 60 && m < 10 ? `${m}m ${s % 60}s` : `${m}m`
  const h = Math.floor(m / 60)
  if (h < 24) return m % 60 && h < 10 ? `${h}h ${m % 60}m` : `${h}h`
  return `${Math.floor(h / 24)}d`
}

export const ago = (t: number, now: number) => (now - t < 45 ? 'just now' : `${duration(now - t).split(' ')[0]} ago`)

export function ms(n: number): string {
  return n >= 1000 ? `${short(n / 1000)} s` : n > 0 && n < 1 ? `${short(n * 1000)} µs` : `${short(n)} ms`
}

/** More digits near 100, where they matter: 99.95% uptime. */
export const percent = (n: number) => `${Number(n.toFixed(n >= 99 ? 2 : n >= 10 ? 0 : 1))}%`

export const count = (n: number) => (n >= 1e6 ? `${short(n / 1e6)}M` : n >= 1e4 ? `${short(n / 1e3)}K` : short(n))

/** A value with its OpenTelemetry unit (UCUM codes). */
export function withUnit(unit: string): (n: number) => string {
  switch (unit) {
    case 'By':
      return size
    case 'By/s':
      return (n) => `${size(n)}/s`
    case 'ms':
      return ms
    case 's':
      return (n) => ms(n * 1000)
    case 'ns':
      return (n) => ms(n / 1e6)
    case '%':
      return percent
    case '1':
    case '':
      return count
    case '1/s':
      return (n) => `${count(n)}/s`
    default:
      // {request} is a note, not a unit.
      return (n) => `${count(n)}${unit.startsWith('{') ? '' : ` ${unit}`}`
  }
}

const f = (o: Intl.DateTimeFormatOptions) => new Intl.DateTimeFormat('en-GB', o)
const time = f({ hour: '2-digit', minute: '2-digit' })
const timeS = f({ hour: '2-digit', minute: '2-digit', second: '2-digit' })
const day = f({ day: 'numeric', month: 'short' })

export const clock = (t: number) => time.format(t * 1000)
export const clockSeconds = (t: number) => timeS.format(t * 1000)
export const date = (t: number) => day.format(t * 1000)
export const dateTime = (t: number) => `${date(t)}, ${clockSeconds(t)}`

/** "14:05", with the date when it is not today. */
export const when = (t: number, now: number) => (date(t) === date(now) ? clock(t) : `${date(t)}, ${clock(t)}`)

/** Nanoseconds as a string, to seconds. */
export const seconds = (ns: string) => Number(ns.slice(0, -6)) / 1000

export const plural = (n: number, one: string, many = `${one}s`) => `${n.toLocaleString('en-GB')} ${n === 1 ? one : many}`

export type Level = 'debug' | 'info' | 'warn' | 'error'
export const level = (severity: number): Level => (severity >= 17 ? 'error' : severity >= 13 ? 'warn' : severity >= 9 ? 'info' : 'debug')

/** ghcr.io/owner/app:3f2a9c1e… → 3f2a9c1 (a commit) or the tag. */
export function version(image: string): string {
  return shortTag(image.split('@')[0]!.split('/').pop()!.split(':')[1] ?? 'latest')
}

export const shortTag = (tag: string) => (/^[0-9a-f]{40}$/.test(tag) ? tag.slice(0, 7) : tag)
