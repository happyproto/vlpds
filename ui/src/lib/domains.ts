/** The served handle domain (leading dot, as describeServer lists them) a
 * handle is under; the longest wins, since one domain can sit under another. */
export function domainOf(handle: string, domains: string[]): string | undefined {
  let best: string | undefined
  for (const d of domains) if (d && handle.length > d.length && handle.endsWith(d) && (!best || d.length > best.length)) best = d
  return best
}

type Described = { availableUserDomains?: string[]; vlpds?: { groupHandleDomains?: string[] } }

/** The served domains a person's handle may be under: describeServer's
 * list without those kept for groups, or the whole list if that leaves none. */
export function personalDomains(d: Described | undefined): string[] {
  const all = d?.availableUserDomains ?? []
  const groups = d?.vlpds?.groupHandleDomains ?? []
  const some = all.filter((x) => !groups.includes(x))
  return some.length ? some : all
}
