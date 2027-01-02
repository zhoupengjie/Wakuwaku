// What a press on a program's button does by the mouse button and the keys
// held, as on Windows 11's own taskbar (zhoupengjie/Wakuwaku#36): the same
// on her taskbar (island.ts) and on hers on other displays (bar.ts), and in
// the tests.
// A press (its event's type, click, auxclick or contextmenu, and button)
// with Shift and Ctrl held or not ({ shift, ctrl }), on a program with
// this many windows open:
//   press       a plain one: one not running starts, one window to the
//               front or down, several their list
//   launch      another of it started (the middle button; Shift)
//   admin       another run as administrator (Ctrl and Shift)
//   next        the next of its windows to the front (Ctrl, several)
//   menu        its menu (a right press)
//   windowMenu  its window's own menu, or one for all its windows (Shift
//               and a right press, while it has any)
//   null        nothing (a right button's auxclick, say: its menu has it)
function pressOf(e: { type: string; button: number }, keys: { shift?: boolean; ctrl?: boolean } | null | undefined, open: number) {
  const { shift = false, ctrl = false } = keys || {}
  if (e.type === 'contextmenu') return shift && open > 0 ? 'windowMenu' : 'menu'
  if (e.button === 1) return 'launch'
  if (e.button !== 0) return null
  if (shift) return ctrl ? 'admin' : 'launch'
  if (ctrl && open > 1) return 'next'
  return 'press'
}

// Ctrl and a press on a program with several windows: the next of them to
// the front, in the order its list shows them (as Windows goes along its
// own): after the one in front, or after the one last brought so within
// CYCLED_MS (its mark in front may not have come yet); the first when
// none of them is.
const CYCLED_MS = 1500
function nextWindow<W extends { id: unknown; front?: boolean }>(windows: W[] | null | undefined, last?: unknown): W | null {
  if (!windows?.length) return null
  let at = last == null ? -1 : windows.findIndex(w => String(w.id) === String(last))
  if (at < 0) at = windows.findIndex(w => w.front)
  return windows[(at + 1) % windows.length]
}

// A file held over a program's button this long (ms): its window to the
// front, or its windows' list open (a card in it held as long: that one),
// as on Windows' own.
const DRAG_HOLD_MS = 500

// Keep places for programs not running, and add new ones as they came.
// At the settings limit, make room for the buttons actually on the strip.
function movedOrder(saved: string[], visible: string[], key: string, target: string, after: boolean) {
  if (key === target || !visible.includes(key) || !visible.includes(target)) return null
  const order = [...new Set([...saved, ...visible])].filter(k => k !== key)
  order.splice(order.indexOf(target) + Number(after), 0, key)
  let spare = 200 - visible.length
  return order.filter(k => visible.includes(k) || spare-- > 0).slice(0, 200)
}

// A program dragged along her taskbar or dock. A null order leaves the
// buttons alone (a strip on another display).
function dragApps(box: HTMLElement, options: {
  order: () => string[] | null
  save: (order: string[]) => void
  closePop: () => void
  isSide: () => boolean
}) {
  const doc = box.ownerDocument
  let press: { id: number; key: string; x: number; y: number; icon?: string } | null = null
  let ghost: HTMLImageElement | null = null
  let marked: HTMLElement | null = null
  let dragged = false

  // Within one button, its nearer edge. At the exact middle, take the
  // far edge so dragging centre to centre moves by a whole button.
  function dropAt(e: PointerEvent, key: string) {
    const side = options.isSide()
    const strip = box.getBoundingClientRect()
    const across = side ? e.clientX - strip.left : e.clientY - strip.top
    if (across < -24 || across > (side ? strip.width : strip.height) + 24) return null
    const along = side ? e.clientY : e.clientX
    const buttons = [...box.querySelectorAll<HTMLElement>('[data-app]')]
    const from = buttons.findIndex(b => b.dataset.app === key)
    if (from < 0) return null
    for (const [i, slot] of buttons.entries()) {
      const r = slot.getBoundingClientRect()
      const end = side ? r.bottom : r.right
      if (along > end && i < buttons.length - 1) continue
      if (i === from) return null
      const mid = end - (side ? r.height : r.width) / 2
      return { slot, after: along > mid || (along === mid && i > from), buttons }
    }
    return null
  }

  function mark(drop: ReturnType<typeof dropAt>) {
    marked?.classList.remove('drop-before', 'drop-after')
    marked = drop?.slot ?? null
    if (drop) drop.slot.classList.add(drop.after ? 'drop-after' : 'drop-before')
  }
  function cancel() {
    press = null
    ghost?.remove()
    ghost = null
    doc.body.classList.remove('win-dragging')
    mark(null)
  }
  box.addEventListener('pointerdown', e => {
    if (e.button !== 0 || !e.isPrimary || options.order() === null) return
    const node = (e.target as Element).closest<HTMLElement>('[data-app]')
    if (!node?.dataset.app) return
    press = { id: e.pointerId, key: node.dataset.app, x: e.clientX, y: e.clientY, icon: node.querySelector<HTMLImageElement>('img')?.src }
  })
  box.addEventListener('pointermove', e => {
    if (press?.id !== e.pointerId) return
    if (!(e.buttons & 1)) return cancel()
    if (!ghost) {
      if (Math.hypot(e.clientX - press.x, e.clientY - press.y) <= 6) return
      // Capture only now: a plain click must reach the button itself.
      try {
        box.setPointerCapture(e.pointerId)
      } catch {
        return cancel()
      }
      ghost = doc.createElement('img')
      ghost.className = 'tghost'
      if (press.icon) ghost.src = press.icon
      doc.body.append(ghost)
      doc.body.classList.add('win-dragging')
      options.closePop()
    }
    ghost.style.left = `${e.clientX - 10}px`
    ghost.style.top = `${e.clientY - 10}px`
    mark(dropAt(e, press.key))
  })
  box.addEventListener('pointerup', e => {
    if (press?.id !== e.pointerId) return
    if (!ghost) return cancel()
    const { key } = press
    const drop = dropAt(e, key)
    cancel()
    dragged = true
    setTimeout(() => (dragged = false), 0)
    const saved = options.order()
    if (!drop || !saved) return
    const order = movedOrder(saved, drop.buttons.map(b => b.dataset.app!), key, drop.slot.dataset.app!, drop.after)
    if (order) options.save(order)
  })
  box.addEventListener('click', e => {
    if (dragged) e.stopImmediatePropagation()
  }, true)
  box.addEventListener('pointercancel', e => { if (press?.id === e.pointerId) cancel() })
  box.addEventListener('lostpointercapture', e => { if (e.target === box && press?.id === e.pointerId) cancel() })
  return () => !!ghost
}

// A button pressed in under the pointer and springing back as it is let
// go, as Windows 11's taskbar buttons are (the user, 2026-11-04: "a click
// shrinks it, springy, then it grows back"): what `selector` finds in
// root, on any mouse button's press, marked `pressing` while held (its
// page's style does the rest: style.css, bar.css). Held in PRESS_MIN_MS at
// least, so a quick click is seen too; a press that never comes up (a
// menu of Windows' took the mouse) let go of after PRESS_MAX_MS. Kept on
// a button its page draws anew in place (island.ts, bar.ts drawWindows).
const PRESS_MIN_MS = 110
const PRESS_MAX_MS = 900
function pressIn(root: HTMLElement, selector: string) {
  const view = root.ownerDocument?.defaultView
  if (!view) return
  let held: Element | null = null
  let leaving: Element | null = null
  let at = 0
  let offTimer: Timer = 0
  let maxTimer: Timer = 0
  const off = (node: Element | null) => node?.classList.remove('pressing')
  const letGo = () => {
    clearTimeout(maxTimer)
    if (!held) return
    off(leaving)
    leaving = held
    held = null
    offTimer = setTimeout(() => {
      off(leaving)
      leaving = null
    }, Math.max(0, PRESS_MIN_MS - (view.performance.now() - at)))
  }
  root.addEventListener(
    'pointerdown',
    e => {
      const node = (e.target as Element | null)?.closest?.(selector)
      if (!node || !root.contains(node) || e.button > 2) return
      if (view.matchMedia?.('(prefers-reduced-motion: reduce)').matches) return
      clearTimeout(offTimer)
      off(leaving)
      off(held)
      leaving = null
      held = node
      at = view.performance.now()
      node.classList.add('pressing')
      clearTimeout(maxTimer)
      maxTimer = setTimeout(letGo, PRESS_MAX_MS)
    },
    true,
  )
  for (const type of ['pointerup', 'pointercancel', 'blur']) view.addEventListener(type, letGo, true)
}

export { pressOf, nextWindow, pressIn, dragApps, movedOrder, CYCLED_MS, DRAG_HOLD_MS, PRESS_MIN_MS }
