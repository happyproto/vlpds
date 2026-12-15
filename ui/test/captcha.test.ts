import assert from 'node:assert/strict'
import { test } from 'node:test'
import { admission, CAPTCHA_COPY, CaptchaProblem, captchaProblem, Provider, signupCaptchaOf } from '../src/lib/captcha.ts'

test('the advertised CAPTCHA is read from vlpds.signupCaptcha', () => {
  assert.deepEqual(signupCaptchaOf({ vlpds: { signupCaptcha: { provider: 'turnstile', siteKey: 'k' } } }), { provider: Provider.Turnstile, siteKey: 'k' })
  assert.deepEqual(signupCaptchaOf({ vlpds: { signupCaptcha: { provider: 'hcaptcha', siteKey: 'h' } } }), { provider: Provider.Hcaptcha, siteKey: 'h' })
})

test('no CAPTCHA without a known provider and a site key', () => {
  assert.equal(signupCaptchaOf({}), null)
  assert.equal(signupCaptchaOf({ vlpds: {} }), null)
  assert.equal(signupCaptchaOf({ vlpds: { signupCaptcha: { provider: 'recaptcha', siteKey: 'k' } } }), null)
  assert.equal(signupCaptchaOf({ vlpds: { signupCaptcha: { provider: 'turnstile' } } }), null)
})

test('an invite skips the CAPTCHA token', () => {
  assert.deepEqual(admission(' hpy-abc ', 'tok'), { inviteCode: 'hpy-abc' })
  assert.deepEqual(admission('', 'tok'), { captchaToken: 'tok' })
  assert.deepEqual(admission('  ', ''), {})
})

test('each CAPTCHA error has the sign-up page’s words', () => {
  assert.equal(CAPTCHA_COPY[captchaProblem('CaptchaRequired')!], 'Please complete the CAPTCHA.')
  assert.equal(CAPTCHA_COPY[captchaProblem('CaptchaFailed')!], "The CAPTCHA didn't pass. Please try it again.")
  assert.equal(CAPTCHA_COPY[captchaProblem('CaptchaUnavailable')!], "We couldn't check the CAPTCHA right now. Please try again.")
  assert.equal(captchaProblem('InvalidInviteCode'), null)
  assert.equal(captchaProblem('RateLimitExceeded'), null)
  assert.equal(CaptchaProblem.Required, 'CaptchaRequired')
})
