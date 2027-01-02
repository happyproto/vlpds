import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readBrand, VLPDS } from '../src/lib/brand.ts'

const doc = (text?: string) => ({ getElementById: (id: string) => (id === 'vlpds-brand' && text !== undefined ? ({ textContent: text } as HTMLElement) : null) })

test('no data block is vlpds', () => {
  assert.deepEqual(readBrand(doc()), VLPDS)
  assert.deepEqual(readBrand(doc('{not json')), VLPDS)
})

test('reads name, logo and links, dropping unsafe ones', () => {
  const b = readBrand(
    doc(
      JSON.stringify({
        name: 'Tidepool',
        label: 'Tidepool',
        logo: '/brand/logo?v=1',
        links: [
          { label: 'Home', url: 'https://tidepool.example' },
          { label: 'Support', url: 'mailto:help@tidepool.example' },
          { label: 'Bad', url: 'javascript:alert(1)' },
          { label: 'Plain', url: 'http://x.example' },
        ],
      }),
    ),
  )
  assert.equal(b.custom, true)
  assert.equal(b.name, 'Tidepool')
  assert.equal(b.logo, '/brand/logo?v=1')
  assert.deepEqual(b.links.map((l) => l.label), ['Home', 'Support'])
})

test('a logo off this origin is ignored; no name falls back to the label', () => {
  const b = readBrand(doc(JSON.stringify({ name: null, label: 'pds.example.com', logo: 'https://evil.example/x.png', links: [] })))
  assert.equal(b.logo, undefined)
  assert.equal(b.name, undefined)
  assert.equal(b.label, 'pds.example.com')
})

test('the console link shows unless the server turns it off, and alone it is not custom branding', () => {
  assert.equal(readBrand(doc(JSON.stringify({ name: 'Tidepool', label: 'Tidepool', links: [] }))).consoleLink, true)
  const b = readBrand(doc(JSON.stringify({ name: null, label: 'pds.example.com', links: [], custom: false, consoleLink: false })))
  assert.equal(b.consoleLink, false)
  assert.equal(b.custom, false)
})

test('reads the site bar, dropping links and buttons that are not https and a cookie name that is not one', () => {
  const b = readBrand(
    doc(
      JSON.stringify({
        name: 'Tidepool',
        label: 'Tidepool',
        links: [],
        header: {
          tag: 'pds',
          links: [
            { label: 'Pricing', url: 'https://tidepool.example/pricing/' },
            { label: 'Mail', url: 'mailto:a@tidepool.example' },
          ],
          buttons: [
            { label: 'Log in', url: 'https://dash.tidepool.example/', primary: false, signedIn: { cookie: 'tp_in', label: 'Dashboard', primary: true } },
            { label: 'Start', url: 'https://dash.tidepool.example/', primary: true, ariaLabel: 'Start: sign up', signedIn: { cookie: 'tp_in', hidden: true } },
            { label: 'Help', url: 'https://tidepool.example/help/', signedIn: { cookie: 'a b', label: 'x' } },
            { label: 'Bad', url: 'javascript:alert(1)' },
          ],
        },
      }),
    ),
  )
  assert.deepEqual(b.header, {
    tag: 'pds',
    links: [{ label: 'Pricing', url: 'https://tidepool.example/pricing/' }],
    buttons: [
      { label: 'Log in', url: 'https://dash.tidepool.example/', primary: false, ariaLabel: undefined, signedIn: { cookie: 'tp_in', label: 'Dashboard', primary: true, hidden: false } },
      { label: 'Start', url: 'https://dash.tidepool.example/', primary: true, ariaLabel: 'Start: sign up', signedIn: { cookie: 'tp_in', label: undefined, primary: false, hidden: true } },
      { label: 'Help', url: 'https://tidepool.example/help/', primary: false, ariaLabel: undefined, signedIn: undefined },
    ],
  })
  assert.equal(readBrand(doc(JSON.stringify({ name: 'Tidepool', label: 'Tidepool', links: [], header: null }))).header, undefined)
})
