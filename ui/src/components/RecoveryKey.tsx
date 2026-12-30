import { useEffect, useState } from 'react'
import { serverName } from '../lib/brand'
import { CopyText, Field, Notice, saveBlob } from './ui'
import { Download } from './icons'
import { checkDidKey, generateRotationKey, type RotationKey } from '../lib/didkey'

/** `privateHex`: only for a key generated here, so the caller can offer it in a backup. */
export type RecoveryKeyChoice = { status: 'empty' } | { status: 'incomplete' } | { status: 'ready'; didKey: string; privateHex?: string }

/** The atproto guide's explanation of rotation keys, linked wherever we offer one. */
export const RECOVERY_KEY_GUIDE = 'https://atproto.com/guides/account-recovery#rotation-keys'

/** What a user-held recovery key does, in a sentence or three (inline: the caller picks the block). */
export function RecoveryKeyExplainer({ server }: { server: string }) {
  return (
    <>
      A recovery key (a <i>rotation key</i>) is a key only you hold that can change your identity. It goes first, ahead of {server}'s, so you can move your
      account to a new host without {server}'s help, and for 72 hours after any change to your identity it can undo that change. If you lose it, you lose this
      recovery option (nothing else changes). If someone else gets it, they could take control of your identity.{' '}
      <a href={RECOVERY_KEY_GUIDE} target="_blank" rel="noopener noreferrer">
        What's a rotation key?
      </a>
    </>
  )
}

/** The saved key file: the same text the OAuth sign-up's recovery key step
 * downloads (src/oauth/rk_page.js), readable by goat and PDS MOOver's restore. */
export function recoveryKeyFile(k: RotationKey, server: string, account?: { did: string; handle: string }): string {
  const who = account ? ` for @${account.handle}` : ''
  return (
    `PLC recovery (rotation) key${who}\n\n` +
    'KEEP THIS FILE SECRET. Anyone who has the private key can take over your identity.\n\n' +
    `This key was made in your browser and never sent to ${server} or anywhere else.\n` +
    `It is first in your DID's rotation keys, so it can recover your account if ${server}\n` +
    "ever fails or acts against you, with a PLC tool such as goat or PDS MOOver's restore.\n" +
    'If you lose it, you lose this recovery option. If someone else gets it, they could take control of your identity.\n' +
    `What a rotation key is: ${RECOVERY_KEY_GUIDE}\n\n` +
    (account ? `DID: ${account.did}\nHandle: @${account.handle}\n` : '') +
    `Public key: ${k.didKey}\n` +
    `Private key (multikey): ${k.privateMultikey}\n` +
    `Private key (secp256k1, hex): ${k.privateHex}\n`
  )
}

/** Paste a did:key, or make one here (`generateOnly`: make one, no paste:
 * the account page, where pasting your own key is a job for other tools).
 * A generated private key lives only in this component's state: shown once,
 * never stored, never sent. */
export function RecoveryKeyPicker({
  onChange,
  account,
  generateOnly,
}: {
  onChange: (c: RecoveryKeyChoice) => void
  account?: { did: string; handle: string }
  generateOnly?: boolean
}) {
  const [mode, setMode] = useState<'generate' | 'paste'>('generate')
  const [pasted, setPasted] = useState('')
  const [made, setMade] = useState<RotationKey>()
  const [saved, setSaved] = useState(false)
  const check = pasted.trim() ? checkDidKey(pasted) : undefined

  useEffect(() => {
    if (mode === 'paste') {
      onChange(!pasted.trim() ? { status: 'empty' } : check?.ok ? { status: 'ready', didKey: pasted.trim() } : { status: 'incomplete' })
    } else {
      onChange(
        !made
          ? { status: 'empty' }
          : saved
            ? {
                status: 'ready',
                didKey: made.didKey,
                privateHex: made.privateHex,
              }
            : { status: 'incomplete' }
      )
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [mode, pasted, made, saved])

  const generate = () => {
    setMade(generateRotationKey())
    setSaved(false)
  }
  const download = () => {
    if (!made) return
    const text = recoveryKeyFile(made, location.host, account)
    saveBlob(new Blob([text], { type: 'text/plain' }), account ? `${account.handle}-recovery-key.txt` : 'recovery-key.txt')
  }

  return (
    <div className="rk">
      {!generateOnly && (
        <div className="rk-modes" role="radiogroup" aria-label="How to add a recovery key">
          <label className="check">
            <input type="radio" name="rk-mode" value="generate" checked={mode === 'generate'} onChange={() => setMode('generate')} />
            <span>Make a new key in this browser</span>
          </label>
          <label className="check">
            <input type="radio" name="rk-mode" value="paste" checked={mode === 'paste'} onChange={() => setMode('paste')} />
            <span>Use a key I already have (paste its did:key)</span>
          </label>
        </div>
      )}
      {mode === 'paste' ? (
        <Field
          label="Public key (did:key)"
          hint={
            check && !check.ok ? (
              <span className="rk-bad">{check.reason}</span>
            ) : check?.ok ? (
              `A valid ${check.curve} key.`
            ) : (
              'secp256k1 (did:key:zQ3s…) or P-256 (did:key:zDn…). Only the public key: never paste a private key into a web page.'
            )
          }
        >
          <input
            type="text"
            name="recovery-did-key"
            value={pasted}
            onChange={(e) => setPasted(e.target.value)}
            autoCapitalize="none"
            autoComplete="off"
            spellCheck={false}
            placeholder="did:key:zQ3s…"
          />
        </Field>
      ) : !made ? (
        <div className="row">
          <button type="button" className="btn" onClick={generate}>
            Generate a recovery key
          </button>
        </div>
      ) : (
        <div className="rk-made">
          <Notice kind="warn">
            <p>
              <b>Save the private key now.</b> It was made in this browser and only its public half is sent to {serverName}: the private key never leaves
              this page, isn't stored anywhere, and can't be shown again. Copy it into a password manager or download it.
            </p>
          </Notice>
          <dl className="dl">
            <dt>Private key (secret)</dt>
            <dd className="rk-private">
              <CopyText text={made.privateMultikey} />
            </dd>
            <dt>Public key (the part {serverName} gets)</dt>
            <dd className="rk-public">
              <CopyText text={made.didKey} />
            </dd>
          </dl>
          <div className="row">
            <button type="button" className="btn sm" onClick={download}>
              <Download />
              Download as a file
            </button>
            <button type="button" className="btn sm quiet" onClick={generate}>
              Make a different one
            </button>
          </div>
          <label className="check">
            <input type="checkbox" name="saved-key" checked={saved} onChange={(e) => setSaved(e.target.checked)} />
            <span>I saved the private key somewhere safe (a password manager, or on paper).</span>
          </label>
        </div>
      )}
    </div>
  )
}
