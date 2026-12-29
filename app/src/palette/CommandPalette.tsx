import { useEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import type { CommandItem } from "./commands";
import { filterCommands } from "./filterCommands";
import { Search, X } from "lucide-react";
import { acquireSurfaceBlocker } from "../web/surfaceVisibility";

type Props = {
  isOpen: boolean;
  onClose: () => void;
  commands: CommandItem[];
};

export function CommandPalette({ isOpen, onClose, commands }: Props) {
  const [query, setQuery] = useState("");
  const [selectedIndex, setSelectedIndex] = useState(0);
  const [mounted, setMounted] = useState(isOpen);
  const [closing, setClosing] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const dialogRef = useRef<HTMLDivElement>(null);
  const backdropRef = useRef<HTMLDivElement>(null);
  const returnFocusRef = useRef<HTMLElement | null>(null);
  const restoreFocusPendingRef = useRef(false);

  const restoreFocus = () => {
    if (!restoreFocusPendingRef.current) return;
    restoreFocusPendingRef.current = false;
    const returnTarget = returnFocusRef.current;
    returnFocusRef.current = null;
    if (returnTarget?.isConnected) returnTarget.focus({ preventScroll: true });
  };

  // Keep the palette mounted for the short exit motion. Reopening while it is leaving
  // cancels the timer, so rapidly tapping Ctrl+K never flashes an empty frame.
  useEffect(() => {
    let timer = 0;
    if (isOpen) {
      if (!restoreFocusPendingRef.current) {
        returnFocusRef.current = document.activeElement instanceof HTMLElement
          ? document.activeElement
          : null;
        restoreFocusPendingRef.current = true;
      }
      setMounted(true);
      setClosing(false);
    } else if (mounted) {
      if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
        setMounted(false);
        setClosing(false);
      } else {
        setClosing(true);
        backdropRef.current?.focus({ preventScroll: true });
        timer = window.setTimeout(() => {
          setMounted(false);
          setClosing(false);
        }, 200);
      }
    }
    return () => window.clearTimeout(timer);
  }, [isOpen, mounted]);

  // Giữ native WebView2 ẩn suốt cả thời gian exit animation (200ms) để không bị chớp đè lên palette.
  useEffect(() => {
    if (!mounted) return;
    return acquireSurfaceBlocker("palette-mounted");
  }, [mounted]);

  const executeCommand = (cmd: CommandItem) => {
    // Thực thi lệnh chủ động không được gọi `restoreFocus()` sau 200ms — nếu không
    // focus sẽ bị giật ngược về panel cũ (hoặc kéo khỏi SettingsModal vừa mở).
    restoreFocusPendingRef.current = false;
    returnFocusRef.current = null;
    cmd.action();
    onClose();
  };

  useEffect(() => {
    if (!isOpen && !mounted) restoreFocus();
  }, [isOpen, mounted]);

  useEffect(() => () => restoreFocus(), []);

  const filtered = useMemo(() => filterCommands(commands, query), [commands, query]);

  useEffect(() => {
    if (isOpen) {
      setQuery("");
      setSelectedIndex(0);
    }
  }, [isOpen]);

  useEffect(() => {
    if (!isOpen || !mounted) return;
    inputRef.current?.focus({ preventScroll: true });
    const frame = window.requestAnimationFrame(() => {
      inputRef.current?.focus({ preventScroll: true });
    });
    return () => window.cancelAnimationFrame(frame);
  }, [isOpen, mounted]);

  useEffect(() => {
    setSelectedIndex(0);
  }, [query]);

  useEffect(() => {
    const list = listRef.current;
    if (!list) return;
    const selectedEl = list.children[selectedIndex] as HTMLElement | undefined;
    if (!selectedEl) return;
    const top = selectedEl.offsetTop;
    const bottom = top + selectedEl.offsetHeight;
    if (top < list.scrollTop) {
      list.scrollTop = top;
    } else if (bottom > list.scrollTop + list.clientHeight) {
      list.scrollTop = bottom - list.clientHeight;
    }
  }, [selectedIndex]);

  if (!mounted) return null;

  const handleKeyDown = (e: React.KeyboardEvent) => {
    if (closing) {
      if (e.key === "Tab") e.preventDefault();
      return;
    }

    if (e.key === "Tab") {
      trapFocus(e, dialogRef.current);
      return;
    }

    if (e.key === "ArrowDown") {
      e.preventDefault();
      setSelectedIndex((prev) => (filtered.length > 0 ? (prev + 1) % filtered.length : 0));
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setSelectedIndex((prev) =>
        filtered.length > 0 ? (prev - 1 + filtered.length) % filtered.length : 0,
      );
    } else if (e.key === "Home" && filtered.length > 0) {
      e.preventDefault();
      setSelectedIndex(0);
    } else if (e.key === "End" && filtered.length > 0) {
      e.preventDefault();
      setSelectedIndex(filtered.length - 1);
    } else if (e.key === "Enter") {
      e.preventDefault();
      if (filtered[selectedIndex]) {
        executeCommand(filtered[selectedIndex]);
      }
    } else if (e.key === "Escape") {
      e.preventDefault();
      onClose();
    }
  };

  return (
    <div
      ref={backdropRef}
      className={"palette-backdrop" + (closing ? " is-closing" : "")}
      onClick={onClose}
      onKeyDown={handleKeyDown}
      tabIndex={-1}
    >
      <div
        ref={dialogRef}
        className="palette-modal"
        onClick={(e) => e.stopPropagation()}
        role="dialog"
        aria-modal="true"
        aria-label="Command palette"
        aria-hidden={closing || undefined}
        inert={closing}
        tabIndex={-1}
      >
        <div className="palette-input-wrap">
          <Search size={18} />
          <input
            ref={inputRef}
            type="text"
            className="palette-input"
            placeholder="Type a command or search actions..."
            aria-label="Search commands"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
          {query && (
            <button
              type="button"
              className="palette-clear-btn"
              onClick={() => {
                setQuery("");
                inputRef.current?.focus({ preventScroll: true });
              }}
              aria-label="Clear search"
              title="Clear search"
            >
              <X size={14} />
            </button>
          )}
          <span className="palette-count" aria-live="polite">
            {filtered.length}/{commands.length}
          </span>
          <kbd className="palette-kbd">Esc</kbd>
        </div>

        <div className="palette-list" ref={listRef} role="listbox" aria-label="Commands">
          {filtered.length === 0 ? (
            <div className="palette-empty">
              <span>No matching commands found</span>
              {query && (
                <button
                  type="button"
                  className="palette-reset-btn"
                  onClick={() => {
                    setQuery("");
                    inputRef.current?.focus({ preventScroll: true });
                  }}
                >
                  Clear filter
                </button>
              )}
            </div>
          ) : (
            filtered.map((cmd, idx) => (
              <div
                key={cmd.id}
                className={`palette-item ${idx === selectedIndex ? "selected" : ""}`}
                style={{ "--palette-order": idx } as CSSProperties}
                role="option"
                aria-selected={idx === selectedIndex}
                onClick={() => executeCommand(cmd)}
                onMouseEnter={() => setSelectedIndex(idx)}
              >
                <span className="palette-item-cat">{cmd.category}</span>
                <span className="palette-item-title">{cmd.title}</span>
                {cmd.shortcut && <kbd className="palette-item-shortcut">{cmd.shortcut}</kbd>}
              </div>
            ))
          )}
        </div>
      </div>
    </div>
  );
}

function trapFocus(event: React.KeyboardEvent, dialog: HTMLElement | null) {
  if (!dialog) return;
  const focusable = getFocusableElements(dialog);
  if (focusable.length === 0) {
    event.preventDefault();
    dialog.focus({ preventScroll: true });
    return;
  }

  const activeIndex = focusable.indexOf(document.activeElement as HTMLElement);
  const atStart = activeIndex <= 0;
  const atEnd = activeIndex === focusable.length - 1;

  if (event.shiftKey && atStart) {
    event.preventDefault();
    focusable[focusable.length - 1].focus({ preventScroll: true });
  } else if (!event.shiftKey && (activeIndex === -1 || atEnd)) {
    event.preventDefault();
    focusable[0].focus({ preventScroll: true });
  }
}

function getFocusableElements(root: HTMLElement): HTMLElement[] {
  const selector = [
    "a[href]",
    "button:not([disabled])",
    "input:not([disabled])",
    "select:not([disabled])",
    "textarea:not([disabled])",
    '[tabindex]:not([tabindex="-1"])',
  ].join(",");

  return Array.from(root.querySelectorAll<HTMLElement>(selector)).filter((element) =>
    !element.hidden &&
    element.getAttribute("aria-hidden") !== "true" &&
    !element.closest('[hidden], [aria-hidden="true"]') &&
    element.getClientRects().length > 0
  );
}
