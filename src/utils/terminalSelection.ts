import type { Terminal } from '@xterm/xterm'

// The terminal paints cells, so WebKit's native text handles can't select them.
export function installTerminalSelection(host: HTMLElement, terminal: Terminal) {
  const screen = host.querySelector<HTMLElement>('.xterm-screen')!
  let timer: number | undefined
  let pointer: number | undefined
  let anchor: number | undefined
  let startX = 0
  let startY = 0
  let offsetX = 0
  let offsetY = 0
  let touchSelection = false
  let dragging = false

  function handle(edge: string) {
    const node = document.createElement('span')
    node.className = 'selection-handle ' + edge
    node.hidden = true
    host.appendChild(node)
    return node
  }
  const left = handle('start')
  const right = handle('end')

  function positionHandles() {
    const range = touchSelection && terminal.getSelectionPosition()
    left.hidden = right.hidden = true
    if (!range) return
    const box = screen.getBoundingClientRect()
    const parent = host.getBoundingClientRect()
    for (const [node, point] of [[left, range.start], [right, range.end]] as const) {
      const row = point.y - terminal.buffer.active.viewportY
      if (row < 0 || row >= terminal.rows) continue
      node.style.left = box.left - parent.left + point.x * box.width / terminal.cols + 'px'
      node.style.top = box.top - parent.top + (row + (node === right ? 1 : 0)) * box.height / terminal.rows + 'px'
      node.hidden = false
    }
  }

  function cell(x: number, y: number) {
    const box = screen.getBoundingClientRect()
    const col = Math.floor((x - box.left) * terminal.cols / box.width)
    const row = Math.floor((y - box.top) * terminal.rows / box.height)
    const line = terminal.buffer.active.viewportY + Math.max(0, Math.min(terminal.rows - 1, row))
    return line * terminal.cols + Math.max(0, Math.min(terminal.cols - 1, col))
  }

  function selectWord(index: number) {
    const row = Math.floor(index / terminal.cols)
    const line = terminal.buffer.active.getLine(row)
    const column = index % terminal.cols
    let first = column
    let last = column
    const filled = (i: number) => Boolean(line?.getCell(i)?.getChars().trim())
    if (filled(column)) {
      while (first > 0 && filled(first - 1)) first--
      while (last + 1 < terminal.cols && filled(last + 1)) last++
    }
    terminal.select(first, row, last - first + 1)
  }

  function down(event: PointerEvent) {
    if (event.pointerType !== 'touch' || !event.isPrimary) return
    pointer = event.pointerId
    startX = event.clientX
    startY = event.clientY
    offsetX = offsetY = 0
    dragging = false
    const range = terminal.getSelectionPosition()
    if (range && (event.target === left || event.target === right)) {
      const start = range.start.y * terminal.cols + range.start.x
      const end = range.end.y * terminal.cols + range.end.x - 1
      dragging = true
      const moving = event.target === left ? start : end
      anchor = event.target === left ? end : start
      // Preserve the finger-to-cell offset when grabbing a handle below a line.
      const box = screen.getBoundingClientRect()
      offsetX = box.left + (moving % terminal.cols + 0.5) * box.width / terminal.cols - startX
      offsetY = box.top + (Math.floor(moving / terminal.cols) - terminal.buffer.active.viewportY + 0.5) * box.height / terminal.rows - startY
      event.preventDefault()
      host.setPointerCapture(pointer)
      return
    }
    timer = window.setTimeout(() => {
      if (pointer === undefined) return
      touchSelection = true
      anchor = cell(startX, startY)
      host.setPointerCapture(pointer)
      selectWord(anchor)
    }, 400)
  }

  function move(event: PointerEvent) {
    if (event.pointerId !== pointer) return
    if (anchor === undefined) {
      if (Math.hypot(event.clientX - startX, event.clientY - startY) > 8) window.clearTimeout(timer)
      return
    }
    event.preventDefault()
    const index = cell(event.clientX + offsetX, event.clientY + offsetY)
    if (!dragging && index === anchor) return
    dragging = true
    const first = Math.min(anchor, index)
    terminal.select(first % terminal.cols, Math.floor(first / terminal.cols), Math.abs(index - anchor) + 1)
  }

  function finish(event: PointerEvent) {
    if (event.pointerId !== pointer) return
    window.clearTimeout(timer)
    if (anchor !== undefined) event.preventDefault()
    pointer = anchor = undefined
  }

  // xterm implements scrolling using touchmove. Suppress it only while dragging.
  function preventScroll(event: TouchEvent) {
    if (anchor === undefined) return
    event.preventDefault()
    event.stopPropagation()
  }

  const listeners = new AbortController()
  const options = { signal: listeners.signal, capture: true, passive: false }
  host.addEventListener('pointerdown', down, options)
  host.addEventListener('pointermove', move, options)
  host.addEventListener('pointerup', finish, options)
  host.addEventListener('pointercancel', finish, options)
  host.addEventListener('touchmove', preventScroll, options)
  host.addEventListener('touchend', preventScroll, options)
  const subscriptions = [
    terminal.onSelectionChange(positionHandles),
    terminal.onScroll(positionHandles),
    terminal.onResize(positionHandles),
  ]
  return () => {
    window.clearTimeout(timer)
    listeners.abort()
    subscriptions.forEach(subscription => subscription.dispose())
    left.remove()
    right.remove()
  }
}
