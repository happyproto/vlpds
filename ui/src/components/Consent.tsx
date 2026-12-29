import { Fragment } from 'react'
import type { Consent as Asked } from '../lib/consent'

/** What creating the account confirms, from describeServer. */
export function Consent({ asked }: { asked: Asked | null }) {
  if (!asked) return null
  const docs = [
    asked.terms && { label: 'Terms of Service', url: asked.terms },
    asked.privacy && { label: 'Privacy Policy', url: asked.privacy },
  ].filter((d): d is { label: string; url: string } => !!d)
  const agree = docs.length > 0 && (
    <>
      agree to the{' '}
      {docs.map((d, i) => (
        <Fragment key={d.url}>
          {i > 0 && ' and '}
          <a href={d.url} target="_blank" rel="noopener noreferrer">
            {d.label}
          </a>
        </Fragment>
      ))}
    </>
  )
  return (
    <p className="small muted consent">
      By creating an account, I{' '}
      {asked.minAge ? (
        <>
          confirm I'm {asked.minAge} or older{agree ? <> and {agree}</> : null}
        </>
      ) : (
        agree
      )}
      .
    </p>
  )
}
