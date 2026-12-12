import { useEffect, useRef, useState } from 'react'
import { CAPTCHA_COPY, CaptchaProblem, renderCaptcha, widgetClass, type SignupCaptcha, type Widget } from '../lib/captcha'
import { Notice } from './ui'

/** The sign-up CAPTCHA's widget, removed when the form goes away. */
export function useCaptcha(captcha: SignupCaptcha | null) {
  const slot = useRef<HTMLDivElement>(null)
  const widget = useRef<Widget | null>(null)
  const [, setSolved] = useState(0)
  const [down, setDown] = useState(false)

  useEffect(() => {
    if (!captcha || !slot.current) return
    let gone = false
    renderCaptcha(slot.current, captcha, () => setSolved((n) => n + 1)).then(
      (w) => (gone ? w.remove() : (widget.current = w)),
      () => setDown(true),
    )
    return () => {
      gone = true
      widget.current?.remove()
      widget.current = null
    }
  }, [captcha])

  return {
    token: () => widget.current?.token() ?? '',
    reset: () => widget.current?.reset(),
    box: (hidden = false) =>
      captcha && (
        <div className="captcha" hidden={hidden}>
          {down ? <Notice kind="err">{CAPTCHA_COPY[CaptchaProblem.Unavailable]}</Notice> : <div className={widgetClass(captcha)} ref={slot} />}
        </div>
      ),
  }
}
