type Result = 'Passed' | 'Warning' | 'Blocked' | 'Not run'
type Check = { label: string; result: Result; detail: string }
export type MailLinkCheck = { url: string; host: string; canOpen: boolean; warnings: string[]; checks: Check[] }

const checkLabels = [
  'URL format', 'Embedded credentials', 'HTTPS', 'Look-alike domain characters',
  'IP address or local hostname', 'Known URL shorteners', 'Possible redirect in the URL',
] as const

export function inspectMailLink(raw: string): MailLinkCheck {
  const checks: Check[] = checkLabels.map((label) => ({ label, result: 'Not run', detail: 'Stopped at a blocking check.' }))
  const warnings: string[] = []
  const record = (i: number, result: Result, detail: string) => {
    checks[i] = { label: checkLabels[i], result, detail }
    if (result === 'Warning' || result === 'Blocked') warnings.push(detail)
  }
  const block = (i: number, reason: string): MailLinkCheck => {
    record(i, 'Blocked', reason)
    return { url: raw, host: '', canOpen: false, warnings, checks }
  }
  if (/[\u0000-\u0020\u007f-\u009f\u202a-\u202e\u2066-\u2069\\]/.test(raw) || !/^https?:\/\/[^/]/i.test(raw)) {
    return block(0, 'Only well-formed, absolute HTTP or HTTPS links can be opened.')
  }
  let url: URL
  try { url = new URL(raw) } catch { return block(0, 'This link is not a valid web address.') }
  record(0, 'Passed', 'The address is a well-formed web URL.')
  if (url.username || url.password || /^https?:\/\/[^/?#]*@/i.test(raw)) {
    return block(1, 'This link contains sign-in information before the real destination.')
  }
  record(1, 'Passed', 'No sign-in information was embedded before the domain.')
  const assess = (i: number, condition: boolean, warning: string, pass: string) => {
    record(i, condition ? 'Warning' : 'Passed', condition ? warning : pass)
  }
  assess(2, url.protocol === 'http:', 'This link uses unencrypted HTTP.', 'The address starts with HTTPS; the certificate was not checked.')
  assess(3, /(^|\.)xn--/i.test(url.hostname), 'The domain uses international characters that can resemble another site.', 'No encoded international domain characters were found.')
  assess(4, /^\d+(?:\.\d+){3}$|^\[|^localhost$|\.localhost$/i.test(url.hostname) || !url.hostname.includes('.'),
    'This destination uses an IP address or a local hostname.', 'The address uses a domain name, not a literal IP or obvious local hostname.')
  assess(5, /^(?:bit\.ly|tinyurl\.com|t\.co|is\.gd|ow\.ly|buff\.ly)$/i.test(url.hostname.replace(/\.$/, '')),
    'This short link hides the final destination.', 'The domain did not match the built-in shortener list.')
  assess(6, [...url.searchParams.values()].some((value) => /^https?:\/\//i.test(value)),
    'This address includes another web address and may redirect you.', 'No full web address was found in its query parameters.')
  return { url: url.href, host: url.host, canOpen: true, warnings, checks }
}
