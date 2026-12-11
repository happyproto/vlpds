import assert from 'node:assert/strict'
import { test } from 'node:test'
import { afterCreate, confirmProblem, ConfirmProblem, currentStep } from '../src/pages/migrate/progress.ts'
import type { Saved } from '../src/pages/migrate/flow.ts'

const created: Saved = {
  did: 'did:plc:aaaaaaaaaaaaaaaaaaaaaaaa',
  oldPds: 'https://old.example',
  oldHandle: 'alice.old.example',
  oldDomains: [],
  checkedAt: 1,
  newHandle: 'alice.hpy.camp',
  email: 'alice@example.com',
  created: true,
  startedAt: 1,
}
const copied: Saved = { ...created, repoDone: true, blobsDone: true, prefsDone: true, backup: 'skipped' }

test('an invite move-in goes from creating straight to copying', () => {
  assert.equal(currentStep(created), 'copy')
})

test('a CAPTCHA move-in confirms its email before anything else moves', () => {
  assert.equal(currentStep({ ...created, emailPending: true }), 'confirm')
  assert.equal(currentStep({ ...copied, emailPending: true }), 'confirm')
  assert.equal(currentStep({ ...copied, identityDone: true, emailPending: true }), 'confirm')
  assert.equal(currentStep({ ...created, emailPending: true, emailConfirmed: true }), 'copy')
})

test('the old account is never switched off while the new one waits on its email', () => {
  const waiting = { ...copied, identityDone: true, emailPending: true, emailConfirmed: false }
  assert.equal(currentStep(waiting), 'confirm')
  assert.equal(currentStep({ ...waiting, emailConfirmed: true }), 'finish')
  assert.equal(currentStep({ ...waiting, emailConfirmed: true, activated: true, oldDeactivated: true }), 'done')
})

test('createAccount’s answer says whether the email must be confirmed', () => {
  assert.deepEqual(afterCreate({}), {})
  assert.deepEqual(afterCreate({ vlpds: { emailConfirmationRequired: true, emailSent: true } }), { emailPending: true, emailUnsent: false })
  assert.deepEqual(afterCreate({ vlpds: { emailConfirmationRequired: true, emailSent: false } }), { emailPending: true, emailUnsent: true })
})

test('confirmEmail’s refusals', () => {
  assert.equal(confirmProblem({ error: 'InvalidToken', message: 'Token is invalid' }), ConfirmProblem.WrongCode)
  assert.equal(confirmProblem({ error: 'ExpiredToken', message: 'Token is expired' }), ConfirmProblem.Expired)
  assert.equal(
    confirmProblem({ error: 'InvalidRequest', message: 'This email address is already in use, please use a different email.' }),
    ConfirmProblem.EmailTaken,
  )
  assert.equal(confirmProblem({ error: 'InvalidRequest', message: 'something else' }), null)
})
