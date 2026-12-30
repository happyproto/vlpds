// What creating an account confirms, from describeServer: the minimum age
// (`vlpds.signupMinAge`, --signup-min-age) and the terms and privacy policy links.

export type Consent = { minAge?: number; terms?: string; privacy?: string }

type Described = { links?: { termsOfService?: unknown; privacyPolicy?: unknown }; vlpds?: { signupMinAge?: unknown } }

const https = (u: unknown): string | undefined => (typeof u === 'string' && /^https:\/\//i.test(u) ? u : undefined)

export function consentOf(d: Described | undefined): Consent | null {
  const age = d?.vlpds?.signupMinAge
  const c: Consent = {
    minAge: typeof age === 'number' && Number.isInteger(age) && age > 0 ? age : undefined,
    terms: https(d?.links?.termsOfService),
    privacy: https(d?.links?.privacyPolicy),
  }
  return c.minAge || c.terms || c.privacy ? c : null
}
