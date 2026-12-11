// Where a saved migration stands, and what createAccount's answer adds to it.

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
