// The sign-up CAPTCHA describeServer advertises (`vlpds.signupCaptcha`),
// rendered explicitly so a single-use token can be replaced after a refusal.

export const Provider = { Turnstile: 'turnstile', Hcaptcha: 'hcaptcha' } as const
export type Provider = (typeof Provider)[keyof typeof Provider]

export type SignupCaptcha = { provider: Provider; siteKey: string }

type Api = {
  render(el: HTMLElement, opts: Record<string, unknown>): string
  getResponse(id: string): string | undefined
  reset(id: string): void
  remove(id: string): void
}

const SCRIPTS: Record<Provider, { src: string; global: 'turnstile' | 'hcaptcha'; widget: string }> = {
  [Provider.Turnstile]: {
    src: 'https://challenges.cloudflare.com/turnstile/v0/api.js?render=explicit',
    global: 'turnstile',
    widget: 'cf-turnstile',
  },
  [Provider.Hcaptcha]: { src: 'https://js.hcaptcha.com/1/api.js?render=explicit', global: 'hcaptcha', widget: 'h-captcha' },
}

/** The advertised CAPTCHA, when it's one this page can show. */
export function signupCaptchaOf(describe: { vlpds?: { signupCaptcha?: { provider?: string; siteKey?: string } } }): SignupCaptcha | null {
  const c = describe.vlpds?.signupCaptcha
  const provider = Object.values(Provider).find((p) => p === c?.provider)
  return provider && c?.siteKey ? { provider, siteKey: c.siteKey } : null
}

export function widgetClass(c: SignupCaptcha): string {
  return SCRIPTS[c.provider].widget
}

const loading = new Map<Provider, Promise<Api>>()

function api(provider: Provider): Promise<Api> {
  const known = loading.get(provider)
  if (known) return known
  const { src, global } = SCRIPTS[provider]
  const p = new Promise<Api>((resolve, reject) => {
    const s = document.createElement('script')
    s.src = src
    s.async = true
    s.onload = () => {
      const a = (window as unknown as Record<string, Api | undefined>)[global]
      if (a) resolve(a)
      else reject(new Error(`${provider} did not load`))
    }
    s.onerror = () => {
      loading.delete(provider)
      reject(new Error(`${provider} did not load`))
    }
    document.head.appendChild(s)
  })
  loading.set(provider, p)
  return p
}

export type Widget = { token(): string; reset(): void; remove(): void }

export async function renderCaptcha(el: HTMLElement, c: SignupCaptcha, onChange: () => void): Promise<Widget> {
  const a = await api(c.provider)
  const opts: Record<string, unknown> = {
    sitekey: c.siteKey,
    theme: 'auto',
    callback: onChange,
    'expired-callback': onChange,
    'error-callback': onChange,
  }
  if (c.provider === Provider.Turnstile) opts.size = 'flexible'
  const id = a.render(el, opts)
  return {
    token: () => a.getResponse(id) ?? '',
    reset: () => {
      a.reset(id)
      onChange()
    },
    remove: () => a.remove(id),
  }
}

export const CaptchaProblem = { Required: 'CaptchaRequired', Failed: 'CaptchaFailed', Unavailable: 'CaptchaUnavailable' } as const
export type CaptchaProblem = (typeof CaptchaProblem)[keyof typeof CaptchaProblem]

export const CAPTCHA_COPY: Record<CaptchaProblem, string> = {
  [CaptchaProblem.Required]: 'Please complete the CAPTCHA.',
  [CaptchaProblem.Failed]: "The CAPTCHA didn't pass. Please try it again.",
  [CaptchaProblem.Unavailable]: "We couldn't check the CAPTCHA right now. Please try again.",
}

export function captchaProblem(error: string): CaptchaProblem | null {
  return Object.values(CaptchaProblem).find((p) => p === error) ?? null
}

/** createAccount's admission: an invite when one is given, else the token. */
export function admission(invite: string, token: string): { inviteCode: string } | { captchaToken: string } | {} {
  const code = invite.trim()
  if (code) return { inviteCode: code }
  return token ? { captchaToken: token } : {}
}
