// HappyProto's theme on the OAuth pages, checked and shot: `node scripts/brand-qa.mjs <dumpDir> [outDir]`,
// where dumpDir holds what `VLPDS_HAPPYPROTO_DUMP=<dumpDir> cargo test --lib brand::tests::dump_happyproto`
// writes (brand/qa.sh runs both). Each page is served with the CSP the server sends with it and shot
// at 1280 and 390 px wide in light and dark, beside its mockup in brand/qa/mockups. Exits 1 when a
// check fails: a CSP violation or script error, sideways scroll, the theme or its fonts missing, the
// vlPDS header label showing, a page that fits the window but isn't centred, or a risk tag in the
// accent or in the other tag's colour.

import { chromium } from 'playwright'
import { createServer } from 'node:http'
import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'

const dump = resolve(process.argv[2] ?? '')
const out = resolve(process.argv[3] ?? 'shots/brand-qa')
mkdirSync(out, { recursive: true })
const fonts = new URL('../public/fonts/', import.meta.url).pathname
const mockups = new URL('../../brand/qa/mockups/', import.meta.url).pathname
const names = readdirSync(dump).filter((f) => f.endsWith('.html')).map((f) => f.slice(0, -5))
if (!names.length) throw new Error(`no pages in ${dump}`)

const server = createServer((req, res) => {
  const path = decodeURIComponent((req.url ?? '/').split('?')[0]).replace(/\.\./g, '')
  try {
    if (path.startsWith('/fonts/')) {
      res.setHeader('content-type', 'font/woff2')
      return res.end(readFileSync(join(fonts, path.slice(7))))
    }
    if (path === '/brand/logo' || path === '/brand/favicon') {
      res.setHeader('content-type', 'image/png')
      return res.end(readFileSync(join(dump, path.slice(1))))
    }
    const name = path.slice(1)
    res.setHeader('content-type', 'text/html; charset=utf-8')
    res.setHeader('content-security-policy', readFileSync(join(dump, `${name}.csp`), 'utf8'))
    res.end(readFileSync(join(dump, `${name}.html`)))
  } catch {
    res.statusCode = 404
    res.end()
  }
})
await new Promise((ok) => server.listen(0, '127.0.0.1', ok))
const base = `http://127.0.0.1:${server.address().port}`

const bg = { light: 'rgb(242, 244, 245)', dark: 'rgb(12, 13, 15)' }
const browser = await chromium.launch()
const failures = []
const rows = []
for (const name of names) {
  for (const [w, theme, size] of [[1280, 'light', 'desktop'], [1280, 'dark', 'desktop'], [390, 'light', 'mobile'], [390, 'dark', 'mobile']]) {
    const tag = `${name}--${theme}-${size}`
    const fail = (why) => failures.push(`${tag}: ${why}`)
    const ctx = await browser.newContext({ viewport: { width: w, height: 860 }, colorScheme: theme, deviceScaleFactor: size === 'mobile' ? 2 : 1 })
    const pg = await ctx.newPage()
    pg.on('pageerror', (e) => fail(`script error: ${e.message}`))
    pg.on('console', (m) => m.type() === 'error' && fail(`console: ${m.text()}`))
    await pg.goto(`${base}/${name}`)
    await pg.evaluate(() => document.fonts.ready)
    const r = await pg.evaluate(() => {
      const css = (el, p) => (el ? getComputedStyle(el)[p] : null)
      const q = (s) => document.querySelector(s)
      const main = q('body > main')
      const box = main.getBoundingClientRect()
      const accent = css(q('button.primary'), 'backgroundColor')
      return {
        themed: getComputedStyle(document.documentElement).getPropertyValue('--hv-bg').trim() !== '',
        font: document.fonts.check('14px "Space Grotesk"') && css(document.body, 'fontFamily').startsWith('"Space Grotesk"'),
        bg: css(document.body, 'backgroundColor'),
        label: [q('.brand > span'), q('.brand > .gh')].some((el) => el && el.offsetParent !== null),
        strata: q('.strata')?.offsetParent != null,
        fits: document.documentElement.scrollHeight <= innerHeight,
        gap: Math.abs(box.top - (innerHeight - box.bottom)),
        wide: document.documentElement.scrollWidth - document.documentElement.clientWidth,
        t1: css(q('.tag.t1'), 'color'),
        t2: css(q('.tag.t2'), 'color'),
        accent,
      }
    })
    if (!r.themed) fail('the theme stylesheet did not apply')
    if (!r.font) fail('Space Grotesk is not the body font')
    if (r.bg !== bg[theme]) fail(`body background ${r.bg}, expected ${bg[theme]}`)
    if (r.label) fail("vlPDS's header label or GitHub link is showing")
    if (r.strata) fail('the strata bar is showing')
    if (r.fits && r.gap > 2) fail(`not centred: ${r.gap.toFixed(1)} px between the top and bottom gaps`)
    if (r.wide > 0) fail(`${r.wide} px of sideways scroll`)
    if (r.t1 && (r.t1 === r.t2 || r.t1 === r.accent)) fail(`the red risk tag is ${r.t1}`)
    if (r.t2 && r.t2 === r.accent) fail(`the amber risk tag is ${r.t2}`)
    await pg.screenshot({ path: `${out}/${tag}.png`, fullPage: true })
    const mockup = existsSync(join(mockups, `${tag}.png`))
    if (mockup) copyFileSync(join(mockups, `${tag}.png`), `${out}/${tag}.mockup.png`)
    rows.push(`<tr><th>${tag}</th><td><img src="${tag}.png"></td><td>${mockup ? `<img src="${tag}.mockup.png">` : 'no mockup'}</td></tr>`)
    await ctx.close()
  }
}
await browser.close()
server.close()
writeFileSync(
  `${out}/index.html`,
  `<!doctype html><meta charset="utf-8"><title>Theme QA</title><style>body{font:14px system-ui;margin:16px}th{text-align:left;vertical-align:top;padding:8px;white-space:nowrap}td{vertical-align:top;padding:8px}img{width:480px;border:1px solid #ccc}</style>` +
    `<h1>Theme QA</h1><p>${failures.length ? failures.map((f) => `<b>${f}</b>`).join('<br>') : 'Every check passed.'}</p>` +
    `<table><tr><th></th><th>Now</th><th>Mockup</th></tr>${rows.join('')}</table>`,
)
for (const f of failures) console.error(f)
console.log(`${out}/index.html: ${names.length} pages, ${failures.length} failed checks`)
process.exit(failures.length ? 1 : 0)
