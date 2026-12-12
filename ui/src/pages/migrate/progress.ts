// Where a saved migration stands, and what createAccount's answer adds to it.

import { admission } from '../../lib/captcha.ts'
import type { Saved, StepId } from './flow'

export function currentStep(s: Saved | null): StepId {
  if (!s) return 'find'
  if (s.finishedAt) return 'done'
  if (!s.checkedAt) return 'check'
  if (!s.newHandle) return 'handle'
  if (!s.created) return 'create'
  // before anything points the identity here: an account that never
  // confirms must leave the old one as the only working copy
  if (s.emailPending && !s.emailConfirmed) return 'confirm'
  if (!(s.repoDone && s.blobsDone && s.prefsDone)) return 'copy'
  if (!s.backup && !s.identityDone) return 'backup'
  if (!s.identityDone) return 'identity'
  if (!(s.activated && s.oldDeactivated)) return 'finish'
  return 'done'
}

export type Created = { vlpds?: { emailConfirmationRequired?: boolean; emailSent?: boolean } }

export function afterCreate(out: Created): Partial<Saved> {
  if (!out.vlpds?.emailConfirmationRequired) return {}
  return { emailPending: true, emailUnsent: out.vlpds.emailSent === false }
}

export const ConfirmProblem = { WrongCode: 'wrong-code', Expired: 'expired', EmailTaken: 'email-taken' } as const
export type ConfirmProblem = (typeof ConfirmProblem)[keyof typeof ConfirmProblem]

export function confirmProblem(e: { error: string; message: string }): ConfirmProblem | null {
  if (e.error === 'ExpiredToken') return ConfirmProblem.Expired
  if (e.error === 'InvalidToken') return ConfirmProblem.WrongCode
  if (e.error === 'InvalidRequest' && /already in use/i.test(e.message)) return ConfirmProblem.EmailTaken
  return null
}

export type CreateAccountInput = {
  did: string
  handle: string
  email: string
  password: string
  invite: string
  /** The old server's service auth for createAccount: only ever the bearer. */
  serviceAuth: string
  /** The widget's answer, if the CAPTCHA was asked. */
  captchaToken: string
}

export function createAccountRequest(i: CreateAccountInput) {
  return {
    auth: `Bearer ${i.serviceAuth}`,
    body: { did: i.did, handle: i.handle, email: i.email, password: i.password, ...admission(i.invite, i.captchaToken) },
  }
}

export type SessionState = { emailConfirmed?: boolean; deletionScheduledAt?: string }

/** An account an earlier try made, signed in to: does it still wait on its email? A move-in that
 * waits has its deletion scheduled; a CAPTCHA try is assumed to have made one that waits. */
export function resumedCreate(s: SessionState, captchaTry: boolean): Partial<Saved> {
  if (s.emailConfirmed) return {}
  if (!s.deletionScheduledAt && !captchaTry) return {}
  return { emailPending: true, emailConfirmed: false }
}
