import { useState } from 'react'
import { QR } from '../../components/QR'
import { Confirm, CopyText, Empty, ErrorNotice, Field, Loading, Notice, PageHead, Panel, Spinner, Status } from '../../components/ui'
import { fmtTime } from '../../lib/format'
import { useAction, useLoad, useSession } from '../../lib/hooks'
import { Link } from '../../lib/router'
import { acall, call, setSession } from '../../lib/xrpc'
import { RecoveryKeys } from './RecoveryKeys'
import { SignInMethods } from './SignInMethods'
import { SignInSecurity } from './SignIns'
import { listCharacters, serverRunsCharacters, type Character } from './Characters'
import { Passkeys, RecoveryCodes, SavedCodes } from './Passkeys'
import { AppScopePicker, serverAppDirectory, wantsChat, type AppScopes } from './AppScopePicker'

export function Security() {
  const [ver, setVer] = useState(0)
  return (
    <>
      <PageHead title="Security" desc="Passkeys and two-factor sign-in, where you've signed in, your recovery key, passwords for apps, and the apps you've connected." />
      <Passkeys onChange={() => setVer((v) => v + 1)} />
      <Totp onChange={() => setVer((v) => v + 1)} />
      <RecoveryCodes ver={ver} />
      <SignInMethods />
      <SignInSecurity ver={ver} />
      <RecoveryKeys />
      <AppPasswords />
      <ConnectedApps />
      <ChangePassword />
    </>
  )
}

// ---------------------------------------------------------------- TOTP

type TotpStatus = { enabled: boolean; pending: boolean; recoveryCodesRemaining: number; enabledAt?: string }

function Totp({ onChange }: { onChange: () => void }) {
  const st = useLoad<TotpStatus>(() => acall('vlpds.server.getTotpStatus'), [])
  const s = useSession()!
  const [setup, setSetup] = useState<{ secret: string; uri: string }>()
  const [code, setCode] = useState('')
  const [codes, setCodes] = useState<string[]>()
  const [disabling, setDisabling] = useState(false)
  const [pw, setPw] = useState('')
  const [dcode, setDcode] = useState('')

  const begin = useAction(async () => setSetup(await acall('vlpds.server.setupTotp', { method: 'POST' })))
  const confirm = useAction(async () => {
    const r = await acall('vlpds.server.confirmTotp', { body: { code: code.replace(/\s/g, '') } })
    setCodes(r.recoveryCodes?.length ? r.recoveryCodes : undefined)
    setSetup(undefined)
    setCode('')
    st.reload()
    onChange()
  })
  const disable = useAction(async () => {
    const c = dcode.replace(/\s/g, '')
    await acall('vlpds.server.disableTotp', { body: { password: pw, ...(/^\d{6}$/.test(c) ? { code: c } : { recoveryCode: dcode.trim() }) } })
    setDisabling(false)
    setPw('')
    setDcode('')
    st.reload()
    onChange()
  })

  const desc = 'Ask for a code from an authenticator app whenever someone signs in with your password. App passwords are not affected.'
  if (codes) return <SavedCodes codes={codes} handle={s.handle} onDone={() => setCodes(undefined)} />

  return (
    <Panel title="Two-factor sign-in" desc={desc} id="totp">
      <ErrorNotice error={st.error} />
      {!st.data ? (
        !st.error && <Loading />
      ) : st.data.enabled ? (
        <>
          <dl className="dl" style={{ marginBottom: 14 }}>
            <dt>Status</dt>
            <dd>
              <Status kind="ok">On</Status>
            </dd>
            <dt>Turned on</dt>
            <dd>{fmtTime(st.data.enabledAt)}</dd>
            <dt>Recovery codes left</dt>
            <dd>
              {st.data.recoveryCodesRemaining}
              {st.data.recoveryCodesRemaining < 3 && <span className="muted"> — get a fresh set under Recovery codes</span>}
            </dd>
          </dl>
          {!disabling ? (
            <button className="btn danger" onClick={() => setDisabling(true)}>
              Turn off two-factor
            </button>
          ) : (
            <form
              onSubmit={(e) => {
                e.preventDefault()
                disable.run()
              }}
            >
              <ErrorNotice error={disable.error} />
              <Field label="Password">
                <input type="password" value={pw} onChange={(e) => setPw(e.target.value)} autoComplete="current-password" required autoFocus />
              </Field>
              <Field label="Authenticator code or recovery code">
                <input type="text" value={dcode} onChange={(e) => setDcode(e.target.value)} autoComplete="one-time-code" spellCheck={false} required />
              </Field>
              <div className="row">
                <button type="button" className="btn" onClick={() => setDisabling(false)}>
                  Cancel
                </button>
                <button className="btn danger solid" disabled={disable.busy}>
                  {disable.busy && <Spinner />}
                  Turn off two-factor
                </button>
              </div>
            </form>
          )}
        </>
      ) : !setup ? (
        <>
          <ErrorNotice error={begin.error} />
          <div className="row">
            <Status kind="idle">Off</Status>
            <div style={{ flex: 1 }} />
            <button className="btn primary" onClick={() => begin.run()} disabled={begin.busy}>
              {begin.busy && <Spinner />}
              Set up authenticator app
            </button>
          </div>
        </>
      ) : (
        <div className="totp-setup">
          <QR text={setup.uri} label="QR code for your authenticator app" />
          <form
            onSubmit={(e) => {
              e.preventDefault()
              confirm.run()
            }}
          >
            <p>Scan the code with an authenticator app such as 1Password, Google Authenticator or Authy. Can't scan it? Enter this key instead:</p>
            <div className="secret" style={{ marginBottom: 14 }}>
              <CopyText text={setup.secret} display={setup.secret.match(/.{1,4}/g)?.join(' ')} />
            </div>
            <ErrorNotice error={confirm.error} />
            <Field label="Code shown in the app">
              <input
                type="text"
                className="code"
                value={code}
                onChange={(e) => setCode(e.target.value)}
                inputMode="numeric"
                autoComplete="one-time-code"
                pattern="[0-9 ]{6,7}"
                required
                autoFocus
              />
            </Field>
            <div className="row">
              <button type="button" className="btn" onClick={() => setSetup(undefined)}>
                Cancel
              </button>
              <button className="btn primary" disabled={confirm.busy}>
                {confirm.busy && <Spinner />}
                Turn on two-factor
              </button>
            </div>
          </form>
        </div>
      )}
    </Panel>
  )
}

// ---------------------------------------------------------------- app passwords

type AppPassword = { name: string; createdAt: string; privileged: boolean; scopes?: string; characters?: string[] }

type Access = 'full' | 'post' | 'read' | 'app' | 'custom' | 'characters'

/** A character password's scopes: its collections (and uploads), or none (anything an app password may). */
function characterScopes(collections: string): string | undefined {
  const cs = collections.split(/[\s,]+/).filter(Boolean)
  return cs.length ? ['atproto', ...cs.map((c) => `repo:${c}`), 'blob:*/*'].join(' ') : undefined
}

const POST_ONLY_SCOPES =
  'atproto repo?collection=app.bsky.feed.like&collection=app.bsky.feed.post&collection=app.bsky.feed.repost&collection=app.bsky.graph.follow&action=create&action=delete blob:*/*'

function readOnlyScopes(appviewAud: string) {
  return `atproto rpc:*?aud=${appviewAud.replace('#', '%23')}`
}

function accessOf(p: AppPassword, appviewAud?: string): Access {
  if (!p.scopes) return 'full'
  if (p.scopes === POST_ONLY_SCOPES) return 'post'
  if (appviewAud && p.scopes === readOnlyScopes(appviewAud)) return 'read'
  return 'custom'
}

function AccessSummary({ p, appviewAud, characters }: { p: AppPassword; appviewAud?: string; characters: Character[] }) {
  if (p.characters) {
    const who = p.characters.includes('*')
      ? ['All your characters']
      : p.characters.map((d) => `@${characters.find((c) => c.did === d)?.handle ?? d}`)
    return (
      <div className="row" style={{ gap: 4 }}>
        <span className="pill amber">Characters only</span>
        {who.map((w) => (
          <span key={w} className="pill">
            {w}
          </span>
        ))}
        {p.scopes
          ?.split(' ')
          .filter((sc) => sc.startsWith('repo:'))
          .map((sc) => (
            <span key={sc} className="pill mono">
              {sc.slice(5)}
            </span>
          ))}
      </div>
    )
  }
  switch (accessOf(p, appviewAud)) {
    case 'full':
      return p.privileged ? <span className="pill amber">Full access, includes DMs</span> : <span className="pill">Full access</span>
    case 'post':
      return <span className="pill">Post only</span>
    case 'read':
      return <span className="pill">Read only</span>
    case 'custom':
      return (
        <div className="row" style={{ gap: 4 }}>
          <span className="pill amber">Custom{p.privileged ? ', DMs allowed' : ''}</span>
          {p.scopes!.split(' ').map((sc) => (
            <span key={sc} className="pill mono scope">
              {sc}
            </span>
          ))}
        </div>
      )
  }
}

function AppPasswords() {
  const list = useLoad<{ passwords: AppPassword[]; appviewAud?: string }>(() => acall('com.atproto.server.listAppPasswords'), [])
  const appviewAud = list.data?.appviewAud
  const [name, setName] = useState('')
  const [access, setAccess] = useState<Access>('full')
  const [custom, setCustom] = useState('')
  const [privileged, setPrivileged] = useState(false)
  const runsCharacters = useLoad(serverRunsCharacters, []).data
  const chars = useLoad(() => (runsCharacters ? listCharacters() : Promise.resolve({ accounts: [], limit: 0 })), [runsCharacters])
  const characters = chars.data?.accounts ?? []
  const [picked, setPicked] = useState<string[]>([])
  const [collections, setCollections] = useState('')
  const directory = useLoad(serverAppDirectory, []).data
  const [fromApp, setFromApp] = useState<AppScopes>()
  const pickApp = (a?: AppScopes) => {
    setFromApp(a)
    if (!a) return
    if (!name.trim()) setName((a.name ?? new URL(a.clientId).hostname).slice(0, 64))
    setPrivileged(wantsChat(a.scopes))
  }
  const [created, setCreated] = useState<{ name: string; password: string }>()
  const [revoking, setRevoking] = useState<string>()
  const create = useAction(async () => {
    const scopes =
      access === 'post'
        ? POST_ONLY_SCOPES
        : access === 'read' && appviewAud
          ? readOnlyScopes(appviewAud)
          : access === 'app'
            ? fromApp?.scopes
            : access === 'custom'
              ? custom.trim()
              : undefined
    const dms = privileged && (access === 'full' || access === 'app' || access === 'custom')
    const body =
      access === 'characters'
        ? { name: name.trim(), characters: picked, ...(characterScopes(collections) ? { scopes: characterScopes(collections) } : {}) }
        : { name: name.trim(), privileged: dms, ...(scopes ? { scopes } : {}) }
    const r = await acall('com.atproto.server.createAppPassword', { body })
    setCreated(r)
    setName('')
    setAccess('full')
    setCustom('')
    setPrivileged(false)
    setPicked([])
    setCollections('')
    setFromApp(undefined)
    list.reload()
  })
  const choice = (value: Access, title: string, desc: string) => (
    <label className="ap-choice">
      <input type="radio" name="ap-access" checked={access === value} onChange={() => setAccess(value)} />
      <div>
        <strong>{title}</strong>
        <div className="small muted">{desc}</div>
      </div>
    </label>
  )
  const revoke = useAction(async (n: string) => {
    await acall('com.atproto.server.revokeAppPassword', { body: { name: n } })
    setRevoking(undefined)
    list.reload()
  })
  const pws = list.data?.passwords ?? []
  return (
    <Panel title="App passwords" desc="Separate passwords for apps that don't support OAuth. They can't change your password, email or two-factor settings." id="app-passwords">
      {created && (
        <Notice kind="ok">
          <p>
            <b>{created.name}</b> created. Copy it now: it won't be shown again.
          </p>
          <div className="password-once">
            <CopyText text={created.password} />
          </div>
          <button className="btn sm" onClick={() => setCreated(undefined)}>
            Done
          </button>
        </Notice>
      )}
      <ErrorNotice error={list.error || revoke.error} />
      {list.loading && !list.data ? (
        <Loading />
      ) : pws.length === 0 ? (
        <Empty title="No app passwords">Create one below for an app that asks for your password.</Empty>
      ) : (
        <div className="table-wrap" style={{ margin: '0 -18px 16px' }}>
          <table className="data">
            <thead>
              <tr>
                <th>Name</th>
                <th>Created</th>
                <th>Access</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {pws.map((p) => (
                <tr key={p.name}>
                  <td className="break">
                    <b>{p.name}</b>
                  </td>
                  <td className="nowrap">{fmtTime(p.createdAt)}</td>
                  <td>
                    <AccessSummary p={p} appviewAud={appviewAud} characters={characters} />
                  </td>
                  <td className="num">
                    <button className="btn danger sm" onClick={() => setRevoking(p.name)}>
                      Revoke
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      <ErrorNotice error={create.error} />
      <form
        onSubmit={(e) => {
          e.preventDefault()
          create.run()
        }}
      >
        <Field label="New app password name">
          <input type="text" value={name} onChange={(e) => setName(e.target.value)} placeholder="e.g. Graysky on my phone" maxLength={64} required />
        </Field>
        <div role="radiogroup" aria-label="What the app may do">
          <p className="small muted" style={{ margin: '0 0 8px' }}>
            What may the app do?
          </p>
          {choice('full', 'Full access', 'Everything a Bluesky app needs: read your feeds, post, follow, edit your profile and settings.')}
          {choice(
            'post',
            'Post only',
            "Post, delete posts, like, repost, follow and upload images. It can't read your feeds or notifications, change your profile, or see DMs. Good for bots."
          )}
          {appviewAud &&
            choice(
              'read',
              'Read only',
              "Read your timeline, profiles and notifications. It can't post, like, follow, upload or change your profile. It can still change app settings kept with Bluesky, such as mutes, saved feeds and which notifications you've seen."
            )}
          {directory &&
            choice(
              'app',
              'Only what the app asks for',
              `Find the app on ${directory}: the password gets the permissions the app asks for when it signs in with OAuth, and nothing else.`
            )}
          {choice('custom', 'Custom', 'Pick exactly what it may do, written as OAuth permissions. For developers.')}
          {runsCharacters &&
            characters.length > 0 &&
            choice(
              'characters',
              'Characters only',
              "A game's password: it signs in as the characters you pick, never as you, and can't change their handle, identity or sign-in."
            )}
        </div>
        {access === 'characters' && (
          <>
            <Field label="Characters" hint="Sign in with the character's handle and this password.">
              <div className="stack" style={{ gap: 4 }}>
                <label className="check">
                  <input type="checkbox" checked={picked.includes('*')} onChange={(e) => setPicked(e.target.checked ? ['*'] : [])} />
                  <span>All my characters, including ones I create later</span>
                </label>
                {!picked.includes('*') &&
                  characters.map((c) => (
                    <label key={c.did} className="check">
                      <input
                        type="checkbox"
                        checked={picked.includes(c.did)}
                        onChange={(e) => setPicked(e.target.checked ? [...picked, c.did] : picked.filter((d) => d !== c.did))}
                      />
                      <span>@{c.handle}</span>
                    </label>
                  ))}
              </div>
            </Field>
            <Field
              label="Collections"
              hint={
                <>
                  Optional: the record types it may write, e.g. <span className="mono">actor.rpg.sprite actor.rpg.stats</span>, plus uploads. Empty: any.
                </>
              }
            >
              <input type="text" className="mono" value={collections} onChange={(e) => setCollections(e.target.value)} />
            </Field>
          </>
        )}
        {access === 'app' && directory && <AppScopePicker directory={directory} picked={fromApp} onPick={pickApp} />}
        {access === 'app' && fromApp?.scopes && (
          <Field label="Permissions">
            <div className="row" style={{ gap: 4 }}>
              {fromApp.scopes.split(' ').map((sc) => (
                <span key={sc} className="pill mono">
                  {sc}
                </span>
              ))}
              <button
                type="button"
                className="btn sm"
                onClick={() => {
                  setCustom(fromApp.scopes)
                  setAccess('custom')
                }}
              >
                Edit as Custom
              </button>
            </div>
          </Field>
        )}
        {access === 'custom' && (
          <Field
            label="Permissions"
            hint={
              <>
                Space-separated OAuth scopes, e.g. <span className="mono">repo:app.bsky.feed.post blob:image/*</span>. DMs need a chat scope too, such as{' '}
                <span className="mono">transition:chat.bsky</span>.
              </>
            }
          >
            <textarea className="mono" value={custom} onChange={(e) => setCustom(e.target.value)} rows={3} required maxLength={2048} />
          </Field>
        )}
        {(access === 'full' || access === 'custom' || (access === 'app' && fromApp)) && (
          <label className="check">
            <input type="checkbox" checked={privileged} onChange={(e) => setPrivileged(e.target.checked)} />
            <span>Allow access to direct messages</span>
          </label>
        )}
        <div className="row end">
          <button className="btn primary" disabled={create.busy || (access === 'characters' && picked.length === 0) || (access === 'app' && !fromApp?.scopes)}>
            {create.busy && <Spinner />}
            Create password
          </button>
        </div>
      </form>
      <Confirm
        open={!!revoking}
        title={`Revoke “${revoking}”?`}
        action="Revoke password"
        danger
        busy={revoke.busy}
        onConfirm={() => revoking && revoke.run(revoking)}
        onClose={() => setRevoking(undefined)}
      >
        Apps using this password are signed out immediately.
      </Confirm>
    </Panel>
  )
}

// ---------------------------------------------------------------- OAuth apps

type Tier = 'control' | 'asYou' | 'thisApp'
type PermLine = { verb: string; objects: string; code: string }
type PermSet = { nsid: string; title?: string | null; detail?: string | null; publisher: string; group: string; ignored: number; unavailable: boolean }
type PermRow = {
  key: string
  label: string
  tier: Tier
  summary: string
  chip: string
  lines: PermLine[]
  notInSet: PermLine[]
  sets: PermSet[]
  includes: string[]
  scopes: string[]
}
type OAuthSession = {
  id: string
  clientId: string
  name?: string
  scope: string
  rows?: PermRow[]
  createdAt: string
  updatedAt: string
  accessExpiresAt: string
}

const TIER_TAG: Record<Tier, string | undefined> = { control: 'Account control', asYou: 'As you', thisApp: undefined }
const TIER_CLASS: Record<Tier, string> = { control: 't1', asYou: 't2', thisApp: 't3' }

function clientName(s: Pick<OAuthSession, 'clientId' | 'name'>) {
  if (s.name) return s.name
  try {
    const u = new URL(s.clientId)
    if (u.hostname === 'localhost' || u.hostname === '127.0.0.1') return 'Development app on this computer'
    return u.hostname
  } catch {
    return s.clientId
  }
}

function fmtDay(s: string) {
  const d = new Date(s)
  if (isNaN(d.getTime())) return s
  const year = d.getFullYear() === new Date().getFullYear() ? undefined : 'numeric'
  return d.toLocaleDateString(undefined, { month: 'short', day: 'numeric', year })
}

function PermLines({ lines }: { lines: PermLine[] }) {
  if (!lines.length) return null
  return (
    <ul className="perm-lines">
      {lines.map((l, i) => (
        <li key={i}>
          {l.verb && <span className="v">{l.verb}</span>}
          {l.objects && <span className="o">{l.objects}</span>}
          {l.code && <code className="mono">{l.code}</code>}
        </li>
      ))}
    </ul>
  )
}

function setNote(s: PermSet) {
  return s.unavailable
    ? `Set published by ${s.publisher}. Its contents couldn't be loaded.`
    : `Set published by ${s.publisher}. Can add ${s.group} permissions later.`
}

/** One row, read-only: the consent screen's row with a dot for its tier. */
function PermRowView({ r }: { r: PermRow }) {
  const tag = r.key !== 'identity' && TIER_TAG[r.tier]
  const head = (
    <>
      <span className="pl">{r.label}</span>
      {tag && <span className={`perm-tag ${TIER_CLASS[r.tier]}`}>{tag}</span>}
      {r.summary && <span className="ps">{r.summary}</span>}
      {r.sets.map((s) => s.title && <span key={s.nsid} className="perm-src">{s.title}</span>)}
    </>
  )
  const inner = (
    <>
      {r.sets.map((s) => (
        <div key={s.nsid}>
          {s.detail && <span className="perm-quote">{s.detail}</span>}
          <span className="perm-note">{setNote(s)}</span>
        </div>
      ))}
      <PermLines lines={r.lines} />
      {r.notInSet.length > 0 && (
        <>
          <span className="perm-note">
            <b>Not in the set</b>
          </span>
          <PermLines lines={r.notInSet} />
        </>
      )}
      {r.includes.length > 0 && <span className="perm-note">Also covers: {r.includes.join(' · ')}</span>}
    </>
  )
  const openable = r.tier !== 'control' && (r.lines.length > 0 || r.notInSet.length > 0 || r.sets.length > 0)
  return (
    <li>
      <span className={`perm-dot ${r.key === 'identity' ? '' : TIER_CLASS[r.tier]}`} aria-hidden="true" />
      <div className="pb">
        {openable ? (
          <details className="perm-row">
            <summary>{head}</summary>
            {inner}
          </details>
        ) : (
          <>
            {head}
            {inner}
          </>
        )}
      </div>
    </li>
  )
}

function AppCard({ x, onRevoke }: { x: OAuthSession; onRevoke: () => void }) {
  const rows = x.rows ?? []
  const chips = rows.filter((r) => r.key !== 'identity')
  return (
    <li className="app-card">
      <div className="ah">
        <div className="an">
          <b>{clientName(x)}</b>
          <code className="mono" title={x.clientId}>
            {x.clientId}
          </code>
        </div>
        <button className="btn danger sm" onClick={onRevoke}>
          Revoke
        </button>
      </div>
      <div className="small muted">
        <span title={fmtTime(x.createdAt)}>Authorized {fmtDay(x.createdAt)}</span> · <span title={fmtTime(x.updatedAt)}>Last used {fmtDay(x.updatedAt)}</span>
      </div>
      {chips.length > 0 && (
        <div className="perm-chips">
          {chips.map((r) => (
            <span key={r.key} className={`perm-chip ${TIER_CLASS[r.tier]}`}>
              {r.chip}
            </span>
          ))}
        </div>
      )}
      <details className="perm-all">
        <summary>Permissions</summary>
        {rows.length > 0 && (
          <ul className="perm-rows">
            {rows.map((r) => (
              <PermRowView key={r.key} r={r} />
            ))}
          </ul>
        )}
        <details className="perm-raw">
          <summary>Granted scopes ({x.scope.split(' ').filter(Boolean).length})</summary>
          <ul>
            {x.scope
              .split(' ')
              .filter(Boolean)
              .map((sc) => (
                <li key={sc} className="mono">
                  {sc}
                </li>
              ))}
          </ul>
        </details>
      </details>
    </li>
  )
}

function ConnectedApps() {
  const list = useLoad<{ sessions: OAuthSession[] }>(() => acall('vlpds.oauth.listSessions'), [])
  const [revoking, setRevoking] = useState<OAuthSession>()
  const revoke = useAction(async (id: string) => {
    await acall('vlpds.oauth.revokeSession', { body: { id } })
    setRevoking(undefined)
    list.reload()
  })
  const ss = list.data?.sessions ?? []
  return (
    <Panel title="Connected apps" desc="Apps you've signed in to with this account through OAuth." id="oauth" flush={ss.length > 0}>
      <ErrorNotice error={list.error || revoke.error} />
      {list.loading && !list.data ? (
        <Loading />
      ) : ss.length === 0 ? (
        <Empty title="No connected apps">When you sign in to an app with your handle, it shows up here.</Empty>
      ) : (
        <ul className="app-cards">
          {ss.map((x) => (
            <AppCard key={x.id} x={x} onRevoke={() => setRevoking(x)} />
          ))}
        </ul>
      )}
      <Confirm
        open={!!revoking}
        title={`Disconnect ${revoking ? clientName(revoking) : ''}?`}
        action="Revoke access"
        danger
        busy={revoke.busy}
        onConfirm={() => revoking && revoke.run(revoking.id)}
        onClose={() => setRevoking(undefined)}
      >
        The app loses access to your account right away. You can connect it again by signing in from the app.
      </Confirm>
    </Panel>
  )
}

// ---------------------------------------------------------------- password

function ChangePassword() {
  const s = useSession()!
  const [sent, setSent] = useState(false)
  const [token, setToken] = useState('')
  const [password, setPassword] = useState('')
  const request = useAction(async () => {
    const info = await acall('com.atproto.server.getSession')
    if (!info.email) throw new Error('Add an email address first: password changes are confirmed by email.')
    await call('com.atproto.server.requestPasswordReset', { body: { email: info.email } })
    setSent(true)
  })
  const reset = useAction(async () => {
    await call('com.atproto.server.resetPassword', { body: { token: token.trim(), password } })
    setSession(null)
  })
  return (
    <Panel title="Password" desc="Changing your password signs out every session and app password session on this account, and removes every trusted browser." id="password">
      <ErrorNotice error={request.error || reset.error} />
      {!sent ? (
        <div className="row">
          <button className="btn" onClick={() => request.run()} disabled={request.busy}>
            {request.busy && <Spinner />}
            Email me a code to change it
          </button>
          <span className="small muted">
            Signed out? Use <Link to="/account/reset">password reset</Link>.
          </span>
        </div>
      ) : (
        <form
          onSubmit={(e) => {
            e.preventDefault()
            reset.run()
          }}
        >
          <Notice>We emailed a code to the address on @{s.handle}.</Notice>
          <Field label="Code">
            <input type="text" value={token} onChange={(e) => setToken(e.target.value)} autoComplete="one-time-code" spellCheck={false} required autoFocus />
          </Field>
          <Field label="New password">
            <input type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="new-password" minLength={8} required />
          </Field>
          <div className="row">
            <button type="button" className="btn" onClick={() => setSent(false)}>
              Cancel
            </button>
            <button className="btn primary" disabled={reset.busy}>
              {reset.busy && <Spinner />}
              Change password and sign out
            </button>
          </div>
        </form>
      )}
    </Panel>
  )
}
