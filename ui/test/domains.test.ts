import { test } from 'node:test'
import assert from 'node:assert/strict'
import { personalDomains } from '../src/lib/domains.ts'

test('personal sign-up leaves out the domains kept for groups', () => {
  const all = ['.hpy.camp', '.groups.hpy.camp']
  assert.deepEqual(personalDomains({ availableUserDomains: all, vlpds: { groupHandleDomains: ['.groups.hpy.camp'] } }), ['.hpy.camp'])
  assert.deepEqual(personalDomains({ availableUserDomains: all }), all)
  assert.deepEqual(personalDomains({ availableUserDomains: ['.groups.hpy.camp'], vlpds: { groupHandleDomains: ['.groups.hpy.camp'] } }), ['.groups.hpy.camp'])
  assert.deepEqual(personalDomains(undefined), [])
})
