import { useEffect, useId, useRef, useState, type ReactNode } from 'react'
import { errText } from '../lib/xrpc'
import { setTheme, useTheme, type Theme } from '../lib/hooks'
import { Link } from '../lib/router'
import * as I from './icons'
import { brand as operatorBrand, VLPDS, type BrandHeader, type HeaderButton } from '../lib/brand'

export function Notice({ kind = 'info', children }: { kind?: 'info' | 'ok' | 'warn' | 'err'; children: ReactNode }) {
  const Icon = kind === 'ok' ? I.Check : kind === 'info' ? I.Info : I.Alert
  return (
    <div className={`notice ${kind === 'info' ? '' : kind}`} role={kind === 'err' ? 'alert' : 'status'}>
      <Icon />
      <div>{children}</div>
    </div>
  )
}

export function ErrorNotice({ error }: { error: unknown }) {
  if (!error) return null
  return <Notice kind="err">{errText(error)}</Notice>
}

/** Cluster-wide admin listings (searchAccounts, getInviteCodes) gather from
 * every node; a peer that didn't answer, or a shard nobody owned mid-move,
 * leaves the list incomplete. */
export type PartialResult = { unreachableNodes?: string[]; missingShards?: number[] }

export function partialOf(r: PartialResult): PartialResult | undefined {
  return r.unreachableNodes?.length || r.missingShards?.length ? { unreachableNodes: r.unreachableNodes, missingShards: r.missingShards } : undefined
}

export function PartialNotice({ partial }: { partial?: PartialResult }) {
  if (!partial) return null
  const nodes = partial.unreachableNodes ?? []
  const shards = partial.missingShards ?? []
  return (
    <Notice kind="warn">
      <p>
        <b>Incomplete results.</b>
        {nodes.length > 0 && <> No answer from {nodes.length === 1 ? 'node' : 'nodes'} <span className="mono">{nodes.join(', ')}</span>.</>}
        {shards.length > 0 && <> {shards.length === 1 ? 'Shard' : `${shards.length} shards`} unowned or unreachable{shards.length <= 8 && <> (<span className="mono">{shards.join(', ')}</span>)</>}.</>}
        {' '}Retry once the cluster settles.
      </p>
    </Notice>
  )
}

export function Spinner({ label = 'Loading' }: { label?: string }) {
  return <span className="spinner" role="status" aria-label={label} />
}

export function Loading() {
  return (
    <div className="empty">
      <Spinner />
    </div>
  )
}

export function Empty({ title, children }: { title: string; children?: ReactNode }) {
  return (
    <div className="empty">
      <strong>{title}</strong>
      {children}
    </div>
  )
}

/** A settings-style console page (a few short tables and forms), held to a readable width instead of the full console. */
export function ConsolePage({
  title,
  intro,
  setup,
  setupLabel = 'Setup',
  actions,
  children,
}: {
  title: ReactNode
  intro?: ReactNode
  setup?: ReactNode
  setupLabel?: string
  actions?: ReactNode
  children: ReactNode
}) {
  return (
    <div className="console-page">
      <div className="console-head">
        <h1>{title}</h1>
        {actions && <div className="row">{actions}</div>}
      </div>
      {(intro || setup) && (
        <div className="page-intro">
          {intro && <p>{intro}</p>}
          {setup && (
            <details className="page-setup">
              <summary>{setupLabel}</summary>
              <div>{setup}</div>
            </details>
          )}
        </div>
      )}
      {children}
    </div>
  )
}

/** One labelled input with its submit button on the same line, the hint and any error underneath. */
export function AddRow({
  label,
  hint,
  error,
  submit,
  extra,
  onSubmit,
  children,
}: {
  label: string
  hint?: ReactNode
  error?: unknown
  submit: ReactNode
  extra?: ReactNode
  onSubmit: () => void
  children: ReactNode
}) {
  return (
    <form
      className="add-row"
      onSubmit={(e) => {
        e.preventDefault()
        onSubmit()
      }}
    >
      <label>
        <span className="label">{label}</span>
        {children}
      </label>
      <div className="add-row-actions">
        {submit}
        {extra}
      </div>
      {hint && <p className="hint">{hint}</p>}
      {!!error && (
        <p className="add-row-error" role="alert">
          <I.Alert />
          {errText(error)}
        </p>
      )}
    </form>
  )
}

function useCopy(text: string) {
  const [done, setDone] = useState(false)
  const timer = useRef<number>(undefined)
  useEffect(() => () => clearTimeout(timer.current), [])
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text)
      setDone(true)
      clearTimeout(timer.current)
      timer.current = window.setTimeout(() => setDone(false), 1400)
    } catch {
      /* clipboard blocked */
    }
  }
  return [done, copy] as const
}

export function CopyText({ text, display, label, mono = true }: { text: string; display?: ReactNode; label?: string; mono?: boolean }) {
  const [done, copy] = useCopy(text)
  return (
    <span className="copy">
      <span className={mono ? 'mono' : ''}>{display ?? text}</span>
      <button type="button" onClick={copy} aria-label={done ? 'Copied' : (label ?? `Copy ${text}`)} title={done ? 'Copied' : (label ?? 'Copy')}>
        {done ? <I.Check /> : <I.Copy />}
      </button>
    </span>
  )
}

/**
 * CopyText for tight spots (one-line table cells): the value itself is the button, so it keeps the
 * cell's truncation. `title` is the hover text, usually the full value when it's cut short.
 * Clicks don't reach the row, which may have its own click handler.
 */
export function CopyValue({
  text,
  display,
  label,
  title,
  mono = true,
  className,
}: {
  text: string
  display?: ReactNode
  label?: string
  title?: string
  mono?: boolean
  className?: string
}) {
  const [done, copy] = useCopy(text)
  return (
    <button
      type="button"
      className={`copyval${mono ? ' mono' : ''}${done ? ' done' : ''}${className ? ` ${className}` : ''}`}
      onClick={(e) => {
        e.stopPropagation()
        copy()
      }}
      aria-label={done ? 'Copied' : (label ?? `Copy ${text}`)}
      title={done ? 'Copied' : (title ?? 'Click to copy')}
    >
      <span className="v">{display ?? text}</span>
      {done ? <I.Check /> : <I.Copy />}
    </button>
  )
}

function SourceLink() {
  return (
    <a className="gh" href={SOURCE_URL} aria-label="Source on GitHub" title="Source on GitHub">
      <I.GitHub />
    </a>
  )
}

export function Panel({
  title,
  desc,
  actions,
  children,
  flush,
  danger,
  id,
}: {
  title?: ReactNode
  desc?: ReactNode
  actions?: ReactNode
  children: ReactNode
  flush?: boolean
  danger?: boolean
  id?: string
}) {
  return (
    <section className={`panel${danger ? ' danger' : ''}`} id={id} aria-labelledby={id ? `${id}-h` : undefined}>
      {(title || actions) && (
        <header>
          <div>
            {title && <h2 id={id ? `${id}-h` : undefined}>{title}</h2>}
            {desc && <p>{desc}</p>}
          </div>
          {actions && <div className="row">{actions}</div>}
        </header>
      )}
      <div className={`body${flush ? ' flush' : ''}`}>{children}</div>
    </section>
  )
}

/** A labelled control. `action` (usually a submit button) sits beside the input, with the hint underneath both. */
export function Field({ label, hint, action, children }: { label: string; hint?: ReactNode; action?: ReactNode; children: ReactNode }) {
  return (
    <div className="field">
      <label>
        <span className="label">{label}</span>
        {action ? (
          <span className="control">
            {children}
            {action}
          </span>
        ) : (
          children
        )}
      </label>
      {hint && <span className="hint">{hint}</span>}
    </div>
  )
}

/** The domain after a handle input in an `.affix`: plain text when the server serves one domain, a picker when it serves several. */
export function DomainAffix({
  domains,
  value,
  onChange,
  placeholder = '…',
}: {
  domains: string[]
  value: string
  onChange: (d: string) => void
  placeholder?: string
}) {
  if (domains.length <= 1) return <span className="mono">{domains[0] || placeholder}</span>
  return (
    <select className="mono" aria-label="Handle domain" value={value} onChange={(e) => onChange(e.target.value)}>
      {domains.map((d) => (
        <option key={d} value={d}>
          {d}
        </option>
      ))}
    </select>
  )
}

export function Status({ kind, children }: { kind: 'ok' | 'warn' | 'bad' | 'idle'; children: ReactNode }) {
  return <span className={`status ${kind}`}>{children}</span>
}

export function PageHead({ title, desc, crumbs }: { title: ReactNode; desc?: ReactNode; crumbs?: { to: string; label: string }[] }) {
  return (
    <div className="pagehead">
      {crumbs && (
        <nav className="crumbs" aria-label="Breadcrumb">
          {crumbs.map((c, i) => (
            <span key={c.to}>
              <Link to={c.to}>{c.label}</Link>
              {i < crumbs.length - 1 && <span aria-hidden="true"> /</span>}
            </span>
          ))}
        </nav>
      )}
      <h1 className="break">{title}</h1>
      {desc && <p>{desc}</p>}
    </div>
  )
}

/** A modal confirmation. `confirmText` (if set) must be typed to enable the action. */
export function Confirm({
  open,
  title,
  children,
  action,
  danger,
  confirmText,
  busy,
  onConfirm,
  onClose,
}: {
  open: boolean
  title: string
  children?: ReactNode
  action: string
  danger?: boolean
  confirmText?: string
  busy?: boolean
  onConfirm: () => void
  onClose: () => void
}) {
  const ref = useRef<HTMLDialogElement>(null)
  const [typed, setTyped] = useState('')
  useEffect(() => {
    const d = ref.current
    if (!d) return
    if (open && !d.open) {
      setTyped('')
      d.showModal()
    } else if (!open && d.open) d.close()
  }, [open])
  const ok = !confirmText || typed.trim() === confirmText
  return (
    <dialog ref={ref} className="modal" onClose={onClose} aria-labelledby="confirm-title">
      <form
        className="inner"
        method="dialog"
        onSubmit={(e) => {
          e.preventDefault()
          if (ok) onConfirm()
        }}
      >
        <h2 id="confirm-title">{title}</h2>
        <div className="muted" style={{ marginBottom: 14 }}>
          {children}
        </div>
        {confirmText && (
          <Field label={`Type ${confirmText} to confirm`}>
            <input type="text" value={typed} onChange={(e) => setTyped(e.target.value)} autoComplete="off" spellCheck={false} />
          </Field>
        )}
        <div className="row end">
          <button type="button" className="btn" onClick={onClose}>
            Cancel
          </button>
          <button type="submit" className={`btn ${danger ? 'danger solid' : 'primary'}`} disabled={!ok || busy}>
            {busy && <Spinner />}
            {action}
          </button>
        </div>
      </form>
    </dialog>
  )
}

const THEME_ICONS: Record<Theme, string> = {
  system: 'M2 3h12v8H2zM5.5 14h5M8 11v3',
  light:
    'M8 10.5a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5zM8 1.5V3M8 13v1.5M1.5 8H3M13 8h1.5M3.4 3.4l1.06 1.06M11.54 11.54l1.06 1.06M3.4 12.6l1.06-1.06M11.54 4.46l1.06-1.06',
  dark: 'M13.5 9.5A5.5 5.5 0 0 1 6.5 2.5a5.5 5.5 0 1 0 7 7z',
}

/** HappyUI's ThemeSwitch (happyproto/design-system), markup, order and icons. */
export function ThemeToggle() {
  const t = useTheme()
  const name = useId()
  const opts: { v: Theme; label: string }[] = [
    { v: 'system', label: 'System' },
    { v: 'light', label: 'Light' },
    { v: 'dark', label: 'Dark' },
  ]
  return (
    <fieldset className="hv-theme-switch">
      <legend className="sr-only">Theme</legend>
      {opts.map(({ v, label }) => (
        <label key={v} title={label}>
          <input type="radio" name={name} value={v} checked={t === v} onChange={() => setTheme(v)} />
          <svg
            className="hv-icon"
            viewBox="0 0 16 16"
            width="16"
            height="16"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.3"
            strokeLinecap="round"
            strokeLinejoin="round"
            aria-hidden="true"
            focusable="false"
          >
            <path d={THEME_ICONS[v]} />
          </svg>
          <span className="sr-only">{label}</span>
        </label>
      ))}
    </fieldset>
  )
}

/** `own`: the operator console and the docs, which keep vlpds's name whatever the branding. */
export function Topbar({ where, own, children }: { where?: string; own?: boolean; children?: ReactNode }) {
  const b = own ? VLPDS : operatorBrand
  return (
    <>
      <header className="topbar">
        <Link to="/" className="wordmark" aria-label={`${b.label} home`}>
          {b.logo ? <img className="logo" src={b.logo} alt={b.name ? '' : b.label} /> : !b.custom && <I.Mark />}
          {b.custom ? b.name : 'vlpds'}
          {where && <span className="where">{where}</span>}
        </Link>
        <div className="spacer" />
        {children}
        <SourceLink />
        <ThemeToggle />
      </header>
      <div className="strata" aria-hidden="true" />
    </>
  )
}

/** Up to this width the site bar's links fold into its menu. */
const SITE_MENU_QUERY = '(max-width: 839px)'

const signedIn = (cookie: string) => document.cookie.split(/;\s*/).includes(`${cookie}=1`)

function HeaderButtonLink({ button }: { button: HeaderButton }) {
  const [label, setLabel] = useState(() => (button.signedIn && signedIn(button.signedIn.cookie) ? button.signedIn.label : button.label))
  useEffect(() => {
    const s = button.signedIn
    if (!s) return
    const relabel = () => setLabel(signedIn(s.cookie) ? s.label : button.label)
    addEventListener('pageshow', relabel)
    return () => removeEventListener('pageshow', relabel)
  }, [button])
  return (
    <a className={button.primary ? 'hv-button hv-button--primary' : 'hv-button'} href={button.url} aria-label={button.ariaLabel}>
      <span className="hv-button-body">{label}</span>
    </a>
  )
}

/**
 * The operator's site bar (`--brand-header-file`), in HappyUI's top bar
 * markup, for the landing and account pages. Without one, the plain header.
 */
export function SiteTopbar({ where, children }: { where?: string; children?: ReactNode }) {
  const header = operatorBrand.header
  return header ? <SiteBar header={header}>{children}</SiteBar> : <Topbar where={where}>{children}</Topbar>
}

function SiteBar({ header, children }: { header: BrandHeader; children?: ReactNode }) {
  const b = operatorBrand
  const panel = useId()
  const bar = useRef<HTMLElement>(null)
  const toggle = useRef<HTMLButtonElement>(null)
  const [open, setOpen] = useState(false)
  useEffect(() => {
    if (!open) return
    const narrow = matchMedia(SITE_MENU_QUERY)
    const widen = () => !narrow.matches && setOpen(false)
    const press = (e: MouseEvent) => {
      const target = e.target instanceof Element ? e.target : null
      if (!target || !bar.current?.contains(target) || (target.closest(`[id="${panel}"]`) && target.closest('a[href]'))) setOpen(false)
    }
    const key = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return
      setOpen(false)
      if (e.target instanceof Node && bar.current?.contains(e.target)) toggle.current?.focus()
    }
    narrow.addEventListener('change', widen)
    document.addEventListener('click', press)
    document.addEventListener('keydown', key)
    return () => {
      narrow.removeEventListener('change', widen)
      document.removeEventListener('click', press)
      document.removeEventListener('keydown', key)
    }
  }, [open, panel])
  return (
    <header ref={bar} className="hv-site-header hv-top-bar" data-menu={open ? 'open' : 'closed'}>
      <div className="hv-site-header-inner">
        <Link to="/" className="hv-site-home" aria-label={`${b.label} home`}>
          {b.logo && <img className="hv-logotype" src={b.logo} alt="" />}
          {b.name && <span className="hv-site-name">{b.name}</span>}
          {header.tag && <span className="hv-site-tag">{header.tag}</span>}
        </Link>
        <button
          ref={toggle}
          className="hv-top-bar-toggle"
          type="button"
          aria-label="Menu"
          aria-expanded={open}
          aria-controls={panel}
          onClick={() => setOpen((o) => !o)}
        >
          <I.Menu />
        </button>
        <div className="hv-top-bar-panel" id={panel}>
          {header.links.length > 0 && (
            <nav className="hv-top-bar-nav" aria-label={b.label}>
              {header.links.map((l) => (
                <a key={l.url + l.label} className="hv-site-link" href={l.url}>
                  {l.label}
                </a>
              ))}
            </nav>
          )}
          <ThemeToggle />
          <div className="hv-top-bar-buttons">
            {children}
            {header.buttons.map((button) => (
              <HeaderButtonLink key={button.url + button.label} button={button} />
            ))}
          </div>
        </div>
      </div>
    </header>
  )
}

const SOURCE_URL = 'https://github.com/jazware/vlpds'

/** The operator's links (home, terms, privacy, support) under the page; nothing when unbranded. */
export function BrandFooter() {
  if (!operatorBrand.links.length) return null
  return (
    <nav className="brand-links" aria-label={operatorBrand.label}>
      {operatorBrand.links.map((l) => (
        <a key={l.label} href={l.url}>
          {l.label}
        </a>
      ))}
    </nav>
  )
}

// ---------------------------------------------------------------- JSON

type LinkFn = (s: string) => string | undefined

export function JsonView({ value, linkFor }: { value: unknown; linkFor?: LinkFn }) {
  return <pre className="json">{render(value, 0, linkFor)}</pre>
}

function render(v: unknown, depth: number, linkFor?: LinkFn): ReactNode {
  const pad = '  '.repeat(depth + 1)
  const end = '  '.repeat(depth)
  if (v === null) return <span className="b">null</span>
  if (typeof v === 'boolean') return <span className="b">{String(v)}</span>
  if (typeof v === 'number') return <span className="n">{v}</span>
  if (typeof v === 'string') {
    const href = linkFor?.(v)
    const s = JSON.stringify(v)
    return href ? (
      <Link to={href} className="s l">
        {s}
      </Link>
    ) : (
      <span className="s">{s}</span>
    )
  }
  if (Array.isArray(v)) {
    if (!v.length) return '[]'
    return (
      <>
        {'[\n'}
        {v.map((x, i) => (
          <span key={i}>
            {pad}
            {render(x, depth + 1, linkFor)}
            {i < v.length - 1 ? ',\n' : '\n'}
          </span>
        ))}
        {end}]
      </>
    )
  }
  if (typeof v === 'object') {
    const entries = Object.entries(v as Record<string, unknown>)
    if (!entries.length) return '{}'
    return (
      <>
        {'{\n'}
        {entries.map(([k, x], i) => (
          <span key={k}>
            {pad}
            <span className="k">{JSON.stringify(k)}</span>: {render(x, depth + 1, linkFor)}
            {i < entries.length - 1 ? ',\n' : '\n'}
          </span>
        ))}
        {end}
        {'}'}
      </>
    )
  }
  return String(v)
}

/** Triggers a browser download of `blob` as `name`. */
export function saveBlob(blob: Blob, name: string) {
  const url = URL.createObjectURL(blob)
  const a = document.createElement('a')
  a.href = url
  a.download = name
  document.body.appendChild(a)
  a.click()
  a.remove()
  setTimeout(() => URL.revokeObjectURL(url), 10_000)
}
