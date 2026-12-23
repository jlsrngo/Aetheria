
const ITEMS = '[role="menuitem"]:not([disabled])'

export function menuTriggerProps(isOpen: boolean) {
  return {
    "aria-haspopup": "menu" as const,
    "aria-expanded": isOpen,
  }
}

export function menuKeyDown(event: React.KeyboardEvent<HTMLDivElement>): void {
  const keys = ["ArrowDown", "ArrowUp", "Home", "End"]
  if (!keys.includes(event.key)) return

  const container = event.currentTarget
  const items = Array.from(container.querySelectorAll<HTMLElement>(ITEMS))
  if (items.length === 0) return

  event.preventDefault()
  const current = items.indexOf(document.activeElement as HTMLElement)

  if (event.key === "Home") {
    items[0]?.focus()
    return
  }
  if (event.key === "End") {
    items[items.length - 1]?.focus()
    return
  }

  const delta = event.key === "ArrowDown" ? 1 : -1
  const next = current < 0 ? (delta === 1 ? 0 : items.length - 1) : (current + delta + items.length) % items.length
  items[next]?.focus()
}

export function menuAutoFocus(container: HTMLElement | null): void {
  if (!container) return
  const trigger = container.parentElement?.querySelector<HTMLElement>('[aria-haspopup="menu"]')
  if (document.activeElement !== trigger) return
  container.querySelector<HTMLElement>(ITEMS)?.focus()
}