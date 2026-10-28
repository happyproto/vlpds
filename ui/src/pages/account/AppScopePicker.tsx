import { useEffect, useState } from 'react'
import { ErrorNotice, Field, Notice, Spinner } from '../../components/ui'
import { useAction } from '../../lib/hooks'
import { acall, call } from '../../lib/xrpc'

/** The app directory the server searches (its host, e.g. atstore.fyi), or undefined if it has none. */
export async function serverAppDirectory(): Promise<string | undefined> {
  try {
    const d = (await call('com.atproto.server.describeServer'))?.vlpds?.appDirectory
    return typeof d === 'string' ? d : undefined
  } catch {
    return undefined
  }
}

type App = { uri: string; name: string; tagline?: string; category?: string }

export type AppScopes = {
  clientId: string
  name?: string
  clientUri?: string
  requested: string
  scopes: string
  sets: { nsid: string; title?: string }[]
  skipped: { scope: string; reason: string }[]
}

/** Whether `scopes` reach DMs, so the password should be privileged. */
export function wantsChat(scopes: string) {
  return scopes.split(' ').some((s) => s === 'transition:chat.bsky' || (s.startsWith('rpc:') && s.includes('chat.bsky')))
}

/**
 * Find an app in the server's directory (or give its client metadata URL)
 * and take the permissions it asks for in OAuth, its permission sets
 * expanded, as an app password's scopes.
 */
export function AppScopePicker({ directory, picked, onPick }: { directory: string; picked?: AppScopes; onPick: (a?: AppScopes) => void }) {
  const [q, setQ] = useState('')
  const [apps, setApps] = useState<App[]>()
  const [clientId, setClientId] = useState('')
  const [byUrl, setByUrl] = useState(false)

  const search = useAction(async (term: string, signal: AbortSignal) => {
    try {
      const r = await acall<{ apps: App[] }>('vlpds.account.searchApps', {
        params: { q: term, limit: 8 },
        signal,
      })
      setApps(r.apps)
    } catch (e) {
      // a newer search replaced this one
      if (!signal.aborted) throw e
    }
  })
  useEffect(() => {
    const term = q.trim()
    if (!term) {
      setApps(undefined)
      return
    }
    const ac = new AbortController()
    const t = setTimeout(() => search.run(term, ac.signal), 300)
    return () => {
      clearTimeout(t)
      ac.abort()
    }
  }, [q])

  const load = useAction(async (params: { uri: string } | { clientId: string }) => {
    onPick(undefined)
    onPick(await acall<AppScopes>('vlpds.account.getAppScopes', { params }))
  })

  if (picked) {
    return (
      <div className="stack" style={{ gap: 8, margin: '0 0 12px' }}>
        <div className="row" style={{ justifyContent: 'space-between' }}>
          <div>
            <strong>{picked.name ?? new URL(picked.clientId).hostname}</strong>
            <div className="small muted mono break">{picked.clientId}</div>
          </div>
          <button type="button" className="btn sm" onClick={() => onPick(undefined)}>
            Pick another app
          </button>
        </div>
        {picked.sets.length > 0 && (
          <p className="small muted" style={{ margin: 0 }}>
            Includes {picked.sets.map((s) => s.title ?? s.nsid).join(', ')}, as it is today: the password won't change if the app's permission sets do.
          </p>
        )}
        {picked.scopes.split(' ').includes('transition:generic') && (
          <Notice kind="warn">
            This app asks for broad access (<span className="mono">transition:generic</span>), so the password can do nearly everything Full access can. To
            limit it, choose Custom.
          </Notice>
        )}
        {picked.skipped.length > 0 && (
          <Notice kind="warn">
            <p>Some of what the app asks for can't go on an app password, so it's left out:</p>
            <ul className="small">
              {picked.skipped.map((s) => (
                <li key={s.scope}>
                  <span className="mono">{s.scope}</span>: {s.reason}
                </li>
              ))}
            </ul>
          </Notice>
        )}
        {!picked.scopes && <Notice kind="err">Nothing the app asks for can go on an app password. Choose Custom and pick its permissions by hand.</Notice>}
      </div>
    )
  }

  return (
    <div style={{ margin: '0 0 12px' }}>
      {byUrl ? (
        <Field
          label="Client metadata URL"
          hint="The URL an app signs in to OAuth with (its client_id), for an app that isn't listed."
          action={
            <button type="button" className="btn sm" onClick={() => setByUrl(false)}>
              Search {directory}
            </button>
          }
        >
          <div className="row" style={{ gap: 8 }}>
            <input
              type="url"
              className="mono"
              value={clientId}
              onChange={(e) => setClientId(e.target.value)}
              placeholder="https://app.example.com/oauth-client-metadata.json"
            />
            <button type="button" className="btn" disabled={load.busy || !clientId.trim()} onClick={() => load.run({ clientId: clientId.trim() })}>
              {load.busy && <Spinner />}
              Look up
            </button>
          </div>
        </Field>
      ) : (
        <Field
          label={`Find the app on ${directory}`}
          action={
            <button type="button" className="btn sm" onClick={() => setByUrl(true)}>
              Not listed?
            </button>
          }
        >
          <input type="search" value={q} onChange={(e) => setQ(e.target.value)} placeholder="e.g. Graysky, Smoke Signal, Frontpage" />
        </Field>
      )}
      <ErrorNotice error={search.error || load.error} />
      {!byUrl && q.trim() && apps && (
        <div className="stack" style={{ gap: 4 }}>
          {apps.length === 0 && !search.busy && <p className="small muted">No apps match “{q.trim()}”.</p>}
          {apps.map((a) => (
            <button key={a.uri} type="button" className="ap-choice" disabled={load.busy} onClick={() => load.run({ uri: a.uri })}>
              <div>
                <strong>{a.name}</strong>
                {a.category && (
                  <span className="pill" style={{ marginLeft: 8 }}>
                    {a.category}
                  </span>
                )}
                {a.tagline && <div className="small muted">{a.tagline}</div>}
              </div>
            </button>
          ))}
        </div>
      )}
      {load.busy && (
        <p className="small muted">
          <Spinner /> Looking up the app's permissions…
        </p>
      )}
    </div>
  )
}
