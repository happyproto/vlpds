import assert from 'node:assert/strict'
import { test } from 'node:test'
import { consentOf } from '../src/lib/consent.ts'

test('the age and the links come from describeServer', () => {
  assert.deepEqual(
    consentOf({ links: { termsOfService: 'https://x.test/terms', privacyPolicy: 'https://x.test/privacy' }, vlpds: { signupMinAge: 18 } }),
    { minAge: 18, terms: 'https://x.test/terms', privacy: 'https://x.test/privacy' },
  )
  assert.deepEqual(consentOf({ vlpds: { signupMinAge: 16 } }), { minAge: 16, terms: undefined, privacy: undefined })
})

test('nothing to confirm without an age or a link', () => {
  assert.equal(consentOf(undefined), null)
  assert.equal(consentOf({}), null)
  assert.equal(consentOf({ links: { termsOfService: 'javascript:alert(1)' }, vlpds: { signupMinAge: 0 } }), null)
  assert.equal(consentOf({ vlpds: { signupMinAge: '18' } }), null)
})
