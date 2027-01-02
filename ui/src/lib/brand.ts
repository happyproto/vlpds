// The operator's branding (docs/operations/branding.md). The server writes it into the landing,
// account, sign-up and /migrate shells as a JSON data block (src/brand.rs `spa_head`), with its
// accent stylesheet, so the header is right on first paint. Absent (unbranded, or the operator
// console and the docs): vlpds's own.

export type BrandLink = { label: string; url: string }
export type SignedIn = { cookie: string; label?: string; primary: boolean; hidden: boolean }
export type HeaderButton = BrandLink & { primary: boolean; ariaLabel?: string; signedIn?: SignedIn }
/** `--brand-header-file`: the operator's site bar on the landing and account pages. */
export type BrandHeader = { tag?: string; links: BrandLink[]; buttons: HeaderButton[] }
export type Brand = {
  /** The operator set something. */
  custom: boolean
  /** The operator's name, if set. */
  name?: string
  /** The name, else the host: the logo's alt text. */
  label: string
  /** Same-origin path of the logo. */
  logo?: string
  links: BrandLink[]
  /** The landing page's "Operator console" button (off with `--hide-console-link`). */
  consoleLink: boolean
  header?: BrandHeader
}

export const VLPDS: Brand = { custom: false, label: 'vlpds', links: [], consoleLink: true }

const safeUrl = (u: unknown): u is string => typeof u === 'string' && /^(https:|mailto:)/i.test(u)
const httpsUrl = (u: unknown): u is string => typeof u === 'string' && /^https:/i.test(u)
const text = (t: unknown): t is string => typeof t === 'string' && t.length > 0

const isLink = (l: unknown): l is BrandLink =>
  !!l && typeof l === 'object' && text((l as BrandLink).label) && httpsUrl((l as BrandLink).url)

function readHeader(h: unknown): BrandHeader | undefined {
  if (!h || typeof h !== 'object') return undefined
  const { tag, links, buttons } = h as { tag?: unknown; links?: unknown; buttons?: unknown }
  const button = (b: unknown): HeaderButton | undefined => {
    if (!isLink(b)) return undefined
    const { primary, ariaLabel, signedIn } = b as { primary?: unknown; ariaLabel?: unknown; signedIn?: unknown }
    const s = signedIn as { cookie?: unknown; label?: unknown; primary?: unknown; hidden?: unknown } | undefined
    const signed: SignedIn | undefined =
      s && typeof s.cookie === 'string' && /^[\w-]{1,64}$/.test(s.cookie)
        ? { cookie: s.cookie, label: text(s.label) ? s.label : undefined, primary: s.primary === true, hidden: s.hidden === true }
        : undefined
    return { label: b.label, url: b.url, primary: primary === true, ariaLabel: text(ariaLabel) ? ariaLabel : undefined, signedIn: signed }
  }
  return {
    tag: text(tag) ? tag : undefined,
    links: Array.isArray(links) ? links.filter(isLink).map(({ label, url }) => ({ label, url })) : [],
    buttons: Array.isArray(buttons) ? buttons.map(button).filter((b): b is HeaderButton => !!b) : [],
  }
}

export function readBrand(doc: Pick<Document, 'getElementById'>): Brand {
  try {
    const raw = doc.getElementById('vlpds-brand')?.textContent
    if (!raw) return VLPDS
    const j = JSON.parse(raw) as {
      name?: unknown
      label?: unknown
      logo?: unknown
      links?: unknown
      custom?: unknown
      consoleLink?: unknown
      header?: unknown
    }
    const name = typeof j.name === 'string' && j.name ? j.name : undefined
    const logo = typeof j.logo === 'string' && j.logo.startsWith('/brand/') ? j.logo : undefined
    const links = Array.isArray(j.links)
      ? j.links.filter((l): l is BrandLink => !!l && typeof l.label === 'string' && safeUrl(l.url))
      : []
    const label = name ?? (typeof j.label === 'string' && j.label ? j.label : 'vlpds')
    return { custom: j.custom !== false, name, label, logo, links, consoleLink: j.consoleLink !== false, header: readHeader(j.header) }
  } catch {
    return VLPDS
  }
}

export const brand = typeof document === 'undefined' ? VLPDS : readBrand(document)

/** What pages call this server: the operator's name, else the host. */
export const serverName = brand.name ?? (typeof location === 'undefined' ? '' : location.hostname)
