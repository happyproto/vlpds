import { useEffect, useState, type ReactNode } from 'react'
import { serverName } from '../../lib/brand'
import { RECOVERY_KEY_GUIDE, RecoveryKeyPicker, type RecoveryKeyChoice } from '../../components/RecoveryKey'
import { ErrorNotice, Field, Loading, Notice, PageHead, Panel, Spinner } from '../../components/ui'
import { useAction, useLoad, useSession } from '../../lib/hooks'
import { acall } from '../../lib/xrpc'

export type PlcData = {
  did: string
  rotationKeys: string[]
  serverKeys: string[]
  recoveryKey: string | null
  recommendedRotationKeys: string[]
}

const here = serverName

/** The account's did:plc rotation keys (an error: not on PLC here, nothing to offer). */
export const usePlcData = () => useLoad<PlcData>(() => acall('vlpds.identity.getPlcData'), [])

/** The keys ahead of this server's own (its rotation key and its operator's
 * recovery key): the ones the account's owner holds. */
export function keysAhead(d: PlcData): string[] {
  const ours = (k: string) => d.serverKeys.includes(k) || k === d.recoveryKey
  const i = d.rotationKeys.findIndex(ours)
  return i < 0 ? [] : d.rotationKeys.slice(0, i)
}

const guide = (
  <a href={RECOVERY_KEY_GUIDE} target="_blank" rel="noopener noreferrer">
    What's a rotation key?
  </a>
)

const why = (
  <>
    A recovery key goes first, ahead of {here}'s, so you can move your account to a new host without {here}'s help and keep your handle and followers. If you
    lose it, you lose this recovery option (nothing else changes). If someone else gets it, they could take control of your identity. {guide}
  </>
)

// ---------------------------------------------------------------- after signing in

// Set when a sign-in completes on this page (not an OAuth sign-in for an app,
// which goes back to the app): the next view offers a recovery key first.
const JUST_SIGNED_IN = 'vlpds.justSignedIn'
// "Not now" there: not asked again at sign-in in this browser for a while
const SNOOZE = 'vlpds.recoveryKeyPrompt'
const SNOOZE_MS = 30 * 86_400_000

export function markSignedIn() {
  try {
    sessionStorage.setItem(JUST_SIGNED_IN, '1')
  } catch {
    /* no storage: no step */
  }
}

export function justSignedIn(): boolean {
  try {
    return sessionStorage.getItem(JUST_SIGNED_IN) === '1'
  } catch {
    return false
  }
}

function clearSignedIn() {
  try {
    sessionStorage.removeItem(JUST_SIGNED_IN)
  } catch {
    /* nothing to clear */
  }
}

function snoozed(did: string): boolean {
  try {
    const at = Number(localStorage.getItem(`${SNOOZE}:${did}`))
    return !!at && Date.now() - at < SNOOZE_MS
  } catch {
    return false
  }
}

function snooze(did: string) {
  try {
    localStorage.setItem(`${SNOOZE}:${did}`, String(Date.now()))
  } catch {
    /* it asks again next time */
  }
}

/**
 * Right after signing in on the account page: with no key of the account's
 * own ahead of this server's, "Protect your identity" before the page asked
 * for; otherwise (or after "Not now", or once added) `children`.
 */
export function AfterSignIn({ children }: { children: ReactNode }) {
  const s = useSession()!
  const [pending, setPending] = useState(justSignedIn)
  const data = usePlcData()
  const d = data.data
  const ask = pending && !!d && !keysAhead(d).length && !snoozed(s.did)
  useEffect(() => {
    // nothing to ask (a key already, snoozed, or not on PLC here): carry on
    if (pending && (data.error || (d && !ask))) {
      clearSignedIn()
      setPending(false)
    }
  }, [pending, data.error, d, ask])
  if (!pending) return <>{children}</>
  if (!ask) return <Loading />
  const finish = () => {
    clearSignedIn()
    setPending(false)
  }
  return (
    <>
      <PageHead
        title="Protect your identity"
        desc={
          <>
            You're signed in as @{s.handle}. Your account has no recovery key of its own yet, so today only {here} can change your identity. {why}
          </>
        }
      />
      <Panel title="Make your recovery key">
        <CreateRecoveryKey
          data={d!}
          cancel="Not now"
          onDone={(changed) => {
            if (!changed) {
              snooze(s.did)
              finish()
            }
          }}
          after={(msg) => (
            <>
              <Notice kind="ok">{msg}</Notice>
              <button type="button" className="btn primary" onClick={finish}>
                Continue
              </button>
            </>
          )}
        />
      </Panel>
    </>
  )
}

// ---------------------------------------------------------------- Security page

/** Top of the Security page: a warning while the account has no key of its
 * own ahead of this server's, opening the create flow in place. */
export function RecoveryKeyWarning({ data, onChange }: { data: PlcData; onChange: () => void }) {
  const [making, setMaking] = useState(false)
  const [done, setDone] = useState<string>()
  if (done) return <Notice kind="ok">{done}</Notice>
  if (keysAhead(data).length) return null
  if (!making)
    return (
      <Notice kind="warn">
        <p>
          <b>Your identity has no recovery key of your own.</b> Today only {here} can change it. {why}
        </p>
        <button type="button" className="btn sm primary" onClick={() => setMaking(true)}>
          Create a recovery key
        </button>
      </Notice>
    )
  return (
    <Panel title="Create a recovery key" id="recovery-key-create">
      <CreateRecoveryKey
        data={data}
        cancel="Cancel"
        onDone={(changed) => {
          setMaking(false)
          if (changed) {
            setDone(changed)
            onChange()
          }
        }}
      />
    </Panel>
  )
}

/** The Security page's Recovery key section: the keys you hold ahead of this
 * server's, each with Replace (in place). Making keys only: pasting or
 * removing your own keys is for identity tools like PDS MOOver. */
export function RecoveryKeys({ data, onChange }: { data: PlcData; onChange: () => void }) {
  const [replacing, setReplacing] = useState<string>()
  const [done, setDone] = useState<string>()
  const mine = keysAhead(data)
  if (!mine.length && !done) return null
  return (
    <Panel
      title="Recovery key"
      desc={
        <>
          A key only you hold that can move your identity to a new host without {here}'s help. {guide}
        </>
      }
      id="recovery-key"
    >
      {done && <Notice kind="ok">{done}</Notice>}
      <ul className="rk-list" aria-label="Your recovery keys">
        {mine.map((k, i) => (
          <li key={k}>
            <span className="mono">{k}</span>
            <span className="row">
              <span className="who">{i === 0 ? 'Yours, first in line' : 'Yours'}</span>
              {!replacing && (
                <button
                  type="button"
                  className="btn sm"
                  onClick={() => {
                    setDone(undefined)
                    setReplacing(k)
                  }}
                >
                  Replace
                </button>
              )}
            </span>
          </li>
        ))}
      </ul>
      {replacing && (
        <CreateRecoveryKey
          data={data}
          replacing={replacing}
          cancel="Cancel"
          onDone={(changed) => {
            setReplacing(undefined)
            if (changed) {
              setDone(changed)
              onChange()
            }
          }}
        />
      )}
    </Panel>
  )
}

// ---------------------------------------------------------------- the flow

/**
 * Make a key in this browser, save it, then the emailed code puts it first in
 * line (replacing `replacing`, when set) in one PLC update. `onDone(message)`
 * once it's added, `onDone()` on cancel; `after`, if given, is shown in place
 * once added instead of calling `onDone`.
 */
function CreateRecoveryKey({
  data: d,
  replacing,
  cancel,
  onDone,
  after,
}: {
  data: PlcData
  replacing?: string
  cancel: string
  onDone: (changed?: string) => void
  after?: (message: string) => ReactNode
}) {
  const s = useSession()
  const [choice, setChoice] = useState<RecoveryKeyChoice>({ status: 'empty' })
  const [rotationKeys, setRotationKeys] = useState<string[]>()
  const [code, setCode] = useState('')
  const [added, setAdded] = useState<string>()

  const request = useAction(async () => {
    if (choice.status !== 'ready') return
    const key = choice.didKey
    await acall('com.atproto.identity.requestPlcOperationSignature', { method: 'POST' })
    setRotationKeys([key, ...d.rotationKeys.filter((k) => k !== key && k !== replacing)])
  })
  const apply = useAction(async () => {
    if (!rotationKeys) return
    const { operation } = await acall('com.atproto.identity.signPlcOperation', { body: { token: code.trim(), rotationKeys } })
    await acall('com.atproto.identity.submitPlcOperation', { body: { operation } })
    const msg = replacing ? 'Your new recovery key replaced the old one and is first in line.' : 'Your recovery key is added. It is now first in line.'
    if (after) setAdded(msg)
    else onDone(msg)
  })

  if (added && after) return <>{after(added)}</>
  if (rotationKeys)
    return (
      <form
        onSubmit={(e) => {
          e.preventDefault()
          apply.run()
        }}
      >
        <Notice>To {replacing ? 'replace your key' : 'add your key'}, enter the code we just emailed you.</Notice>
        <ErrorNotice error={apply.error} />
        <Field label="Code from your email" hint="It looks like ABCDE-12345.">
          <input
            type="text"
            name="plc-token"
            value={code}
            onChange={(e) => setCode(e.target.value)}
            autoComplete="one-time-code"
            spellCheck={false}
            required
            autoFocus
          />
        </Field>
        <div className="row end">
          <button type="button" className="btn" onClick={() => onDone()}>
            {cancel}
          </button>
          <button className="btn primary" disabled={apply.busy}>
            {apply.busy && <Spinner />}
            {replacing ? 'Replace key' : 'Add recovery key'}
          </button>
        </div>
      </form>
    )
  return (
    <form
      onSubmit={(e) => {
        e.preventDefault()
        request.run()
      }}
    >
      {replacing && (
        <Notice>
          <p>
            A new key takes the place of <span className="mono small">{replacing}</span>, first in line, in one change. For 72 hours after it, the old key can
            still undo the change. If you're replacing it because someone else may have it, keep an eye on your identity until then.
          </p>
        </Notice>
      )}
      <RecoveryKeyPicker generateOnly onChange={setChoice} account={s ? { did: d.did, handle: s.handle } : undefined} />
      <ErrorNotice error={request.error} />
      <div className="row end">
        <button type="button" className="btn" onClick={() => onDone()}>
          {cancel}
        </button>
        <button className="btn primary" disabled={choice.status !== 'ready' || request.busy}>
          {request.busy && <Spinner />}
          Continue
        </button>
      </div>
    </form>
  )
}
