import { useMemo, useState, type FormEvent } from 'react'
import { useCaptcha } from '../../components/Captcha'
import { Consent } from '../../components/Consent'
import { BrandFooter, DomainAffix, ErrorNotice, Field, Notice, Spinner, Topbar } from '../../components/ui'
import { serverName } from '../../lib/brand'
import { domainOf, personalDomains } from '../../lib/domains'
import { safeNext } from '../../lib/groups'
import { useLoad } from '../../lib/hooks'
import { Link, navigate, useSearch } from '../../lib/router'
import { acall, call, setSession, XrpcError } from '../../lib/xrpc'
import { admission, CAPTCHA_COPY, CaptchaProblem, captchaProblem, signupCaptchaOf } from '../../lib/captcha'
import { consentOf } from '../../lib/consent'
import { markSignedIn } from './RecoveryKeys'

type Describe = {
  availableUserDomains: string[]
  inviteCodeRequired?: boolean
  links?: { termsOfService?: string; privacyPolicy?: string }
  vlpds?: {
    signupMinAge?: number
    signupEmailConfirmation?: boolean
    groups?: boolean
    groupHandleDomains?: string[]
    signupCaptcha?: { provider?: string; siteKey?: string }
  }
}

/** A sign-up waiting for its email (vlpds.account.startSignup), kept for a
 * reload of this tab. */
type Pending = { token: string; email: string; handle: string; sent: boolean; notice?: string; inbox?: boolean }
const PKEY = 'vlpds.pendingSignup'

function loadPending(): Pending | null {
  try {
    const s = sessionStorage.getItem(PKEY)
    return s ? JSON.parse(s) : null
  } catch {
    return null
  }
}

function savePending(p: Pending | null) {
  try {
    if (p) sessionStorage.setItem(PKEY, JSON.stringify(p))
    else sessionStorage.removeItem(PKEY)
  } catch {
    // private mode: only this page's state
  }
}

/**
 * With --groups, an inbox for group invites if they asked for one (vlpds.groups.createInbox), so
 * groups on other servers can invite them. Best effort: the account page offers it again.
 */
async function makeInbox(want: boolean | undefined) {
  if (want) await acall('vlpds.groups.createInbox', { body: {} }).catch(() => {})
}

/** Where a new account goes: back to the join page it came from (`?next=`), else its overview. */
const afterSignUp = () => safeNext(new URLSearchParams(location.search).get('next')) ?? '/account'

/** Account creation (com.atproto.server.createAccount; with
 * --require-email-confirmation, vlpds.account.startSignup and the mailed
 * code). Apps that want a new account send people through OAuth with
 * prompt=create, which has its own server-rendered sign-up step; this page
 * is for signing up here directly. */
export function SignUp() {
  const q = useSearch()
  const d = useLoad<Describe>(() => call('com.atproto.server.describeServer'), [])
  const [handle, setHandle] = useState('')
  const [email, setEmail] = useState('')
  const [password, setPassword] = useState('')
  const [invite, setInvite] = useState(q.get('invite') ?? '')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<unknown>()
  const [picked, setPicked] = useState<string>()
  const [pending, setPendingState] = useState<Pending | null>(loadPending)
  const [inbox, setInbox] = useState(false)
  const setPending = (p: Pending | null) => {
    savePending(p)
    setPendingState(p)
  }
  const domains = personalDomains(d.data)
  // ?domain=at.example.org: an operator's sign-up link for one of the domains
  const linked = `.${(q.get('domain') ?? '').trim().toLowerCase().replace(/^[@.]+/, '')}`
  const domain = picked ?? (domains.includes(linked) ? linked : (domains[0] ?? ''))
  const inviteRequired = !!d.data?.inviteCodeRequired
  const captcha = useMemo(() => (d.data ? signupCaptchaOf(d.data) : null), [d.data])
  const widget = useCaptcha(captcha)
  const needsCaptcha = !!captcha && !invite.trim()
  const groups = !!d.data?.vlpds?.groups
  const label = handle.trim().replace(/^@/, '').toLowerCase()
  const under = domainOf(label, domains)

  const submit = async (e: FormEvent) => {
    e.preventDefault()
    const token = needsCaptcha ? widget.token() : ''
    if (needsCaptcha && !token) {
      setError(new XrpcError(400, CaptchaProblem.Required, CAPTCHA_COPY[CaptchaProblem.Required]))
      return
    }
    setBusy(true)
    setError(undefined)
    try {
      const full = under ? label : `${label}${domain}`
      const body = { handle: full, email: email.trim(), password, ...admission(invite, token) }
      if (d.data?.vlpds?.signupEmailConfirmation) {
        const out = await call('vlpds.account.startSignup', { body })
        setPending({ token: out.signupToken, email: out.email, handle: out.handle, sent: !!out.emailSent, notice: out.message, inbox: groups && inbox })
        return
      }
      const out = await call('com.atproto.server.createAccount', { body })
      markSignedIn()
      setSession(out)
      await makeInbox(groups && inbox)
      navigate(afterSignUp(), { replace: true })
    } catch (err) {
      if (token) widget.reset()
      setError(err)
    } finally {
      setBusy(false)
    }
  }
  const problem = error instanceof XrpcError ? captchaProblem(error.error) : null

  if (pending) {
    return (
      <CheckEmail
        pending={pending}
        onChange={setPending}
        onBack={() => {
          // the form again, as it was: the handle and password are still here
          call('vlpds.account.cancelSignup', { body: { signupToken: pending.token } }).catch(() => {})
          setPending(null)
          setEmail('')
          if (!handle) setHandle(pending.handle.split('.')[0])
        }}
      />
    )
  }

  return (
    <>
      <Topbar where="Account" />
      <main className="signin">
        <div className="card">
          <div className="inner">
            <form id="signup" name="signup" method="post" action="/account/signup" onSubmit={submit}>
              <input type="text" id="username" name="username" autoComplete="username" value={label ? (under ? label : `${label}${domain}`) : ''} readOnly hidden tabIndex={-1} aria-hidden="true" />
              <h1>Create an account</h1>
              <p className="sub">Your repository, handle and keys live on {serverName}. You can move to another server later.</p>
              {d.error ? <Notice kind="err">Server info unavailable; try again shortly.</Notice> : null}
              {problem ? <Notice kind="err">{CAPTCHA_COPY[problem]}</Notice> : <ErrorNotice error={error} />}
              <Field label="Handle" hint="3 to 18 letters, digits or hyphens. You can switch to your own domain later.">
                <span className="affix">
                  <input
                    type="text"
                    id="handle"
                    name="handle"
                    value={handle}
                    onChange={(e) => {
                      setHandle(e.target.value)
                      const u = domainOf(e.target.value.trim().replace(/^@/, '').toLowerCase(), domains)
                      if (u) setPicked(u)
                    }}
                    autoComplete="off"
                    data-1p-ignore
                    autoCapitalize="none"
                    spellCheck={false}
                    minLength={3}
                    required
                    autoFocus
                  />
                  <DomainAffix
                    domains={domains}
                    value={domain}
                    onChange={(x) => {
                      setPicked(x)
                      if (under) setHandle(label.slice(0, -under.length))
                    }}
                  />
                </span>
              </Field>
              <Field label="Email" hint="For password resets and account deletion codes.">
                <input type="email" id="email" name="email" value={email} onChange={(e) => setEmail(e.target.value)} autoComplete="email" required />
              </Field>
              <Field label="Password">
                <input
                  type="password"
                  id="new-password"
                  name="new-password"
                  value={password}
                  onChange={(e) => setPassword(e.target.value)}
                  autoComplete="new-password"
                  minLength={8}
                  maxLength={256}
                  required
                />
              </Field>
              {inviteRequired && (
                <Field
                  label="Invite code"
                  hint={captcha ? 'With an invite, you can skip the CAPTCHA.' : 'This server only accepts new accounts with an invite.'}
                >
                  <input
                    type="text"
                    id="invite-code"
                    name="invite-code"
                    value={invite}
                    onChange={(e) => setInvite(e.target.value)}
                    autoComplete="off"
                    autoCapitalize="none"
                    spellCheck={false}
                    required={!captcha}
                  />
                </Field>
              )}
              {widget.box(!needsCaptcha)}
              {groups && (
                <label className="check">
                  <input type="checkbox" checked={inbox} onChange={(e) => setInbox(e.target.checked)} />
                  <span>
                    Receive group invites
                    <span className="small muted" style={{ display: 'block' }}>
                      An inbox where groups on other servers can leave you an invite. Groups here can invite you without one. You can make it later, under
                      Groups.
                    </span>
                  </span>
                </label>
              )}
              <div className="row between">
                <Link to="/account" className="small">
                  Already have an account? Sign in
                </Link>
                <button type="submit" className="btn primary" disabled={busy || !d.data}>
                  {busy && <Spinner />}
                  Create account
                </button>
              </div>
              <Consent asked={consentOf(d.data)} />
            </form>
          </div>
        </div>
        <BrandFooter />
      </main>
    </>
  )
}

/** "Check your email": the code from the mail creates the account. The
 * mail's link works too, in any browser; then Confirm with no code here. */
function CheckEmail({ pending, onChange, onBack }: { pending: Pending; onChange: (p: Pending | null) => void; onBack: () => void }) {
  const [code, setCode] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<unknown>()
  const [notice, setNotice] = useState<string | undefined>(pending.notice)

  const confirm = async (e: FormEvent) => {
    e.preventDefault()
    setBusy(true)
    setError(undefined)
    setNotice(undefined)
    try {
      const out = await call('vlpds.account.confirmSignup', { body: { signupToken: pending.token, code: code.trim() || undefined } })
      onChange(null)
      markSignedIn()
      setSession(out)
      await makeInbox(pending.inbox)
      navigate(afterSignUp(), { replace: true })
    } catch (err) {
      if (err instanceof XrpcError && err.error === 'ExpiredSignup') onChange(null)
      setError(err)
    } finally {
      setBusy(false)
    }
  }

  const resend = async () => {
    setBusy(true)
    setError(undefined)
    setNotice(undefined)
    try {
      await call('vlpds.account.resendSignupCode', { body: { signupToken: pending.token } })
      onChange({ ...pending, sent: true, notice: undefined })
      setNotice(`We sent a new code to ${pending.email}.`)
    } catch (err) {
      setError(err)
    } finally {
      setBusy(false)
    }
  }

  return (
    <>
      <Topbar where="Account" />
      <main className="signin">
        <div className="card">
          <div className="inner">
            <form id="signup-confirm" name="signup-confirm" method="post" action="/account/signup" onSubmit={confirm}>
              <h1>Check your email</h1>
              {pending.sent ? (
                <p className="sub">
                  We sent a 6-digit code to <b>{pending.email}</b>. Enter it to create <b>@{pending.handle}</b>.
                </p>
              ) : (
                <p className="sub">
                  Your sign-up for <b>@{pending.handle}</b> is saved. We'll send a 6-digit code to <b>{pending.email}</b> to confirm it's yours.
                </p>
              )}
              {notice && <Notice kind={pending.sent ? 'ok' : 'warn'}>{notice}</Notice>}
              <ErrorNotice error={error} />
              <Field label="Code" hint="The email also has a link that confirms with one click, on any device. If you open it somewhere else, come back here and choose Confirm.">
                <input
                  type="text"
                  id="one-time-code"
                  name="one-time-code"
                  value={code}
                  onChange={(e) => setCode(e.target.value)}
                  inputMode="numeric"
                  autoComplete="one-time-code"
                  maxLength={9}
                  spellCheck={false}
                  autoFocus
                />
              </Field>
              <div className="row end">
                <button type="submit" className="btn primary" disabled={busy}>
                  {busy && <Spinner />}
                  Confirm
                </button>
              </div>
              <div className="row" style={{ marginTop: 14 }}>
                <span className="small">No email? Check your spam folder, or:</span>
                <button type="button" className="btn quiet sm" onClick={resend} disabled={busy}>
                  Resend code
                </button>
                <button type="button" className="btn quiet sm" onClick={onBack} disabled={busy}>
                  Use a different email
                </button>
              </div>
            </form>
          </div>
        </div>
        <BrandFooter />
      </main>
    </>
  )
}
