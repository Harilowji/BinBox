import { useEffect, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";

const WIDTH = 64;
const VIEW_WIDTH = 960;
const VIEW_HEIGHT = 92;
const ACTIVE_POLL_MS = 90;
const SILENT_POLL_MS = 350;
const SETTLE_EPSILON = 0.015;

function smoothPath(levels: number[], scale = 1, offset = 0): string {
  if (!levels.length) return "";
  const xAt = (index: number) => (index / (WIDTH - 1)) * VIEW_WIDTH;
  const yAt = (index: number) => (
    VIEW_HEIGHT - 11 - Math.min(8, levels[index]) / 8 * (VIEW_HEIGHT - 28) * scale + offset
  );
  let path = `M 0 ${yAt(0)}`;
  for (let index = 1; index < levels.length - 1; index += 1) {
    const currentX = xAt(index);
    const currentY = yAt(index);
    const nextX = xAt(index + 1);
    const nextY = yAt(index + 1);
    path += ` Q ${currentX} ${currentY} ${(currentX + nextX) / 2} ${(currentY + nextY) / 2}`;
  }
  const lastIndex = levels.length - 1;
  return `${path} L ${xAt(lastIndex)} ${yAt(lastIndex)}`;
}

type AudioLevels = { levels: number[] };

const EMPTY_LEVELS = Array<number>(WIDTH).fill(0);
const INITIAL_PATH = smoothPath(EMPTY_LEVELS);
const INITIAL_FILL = `${INITIAL_PATH} L ${VIEW_WIDTH} ${VIEW_HEIGHT} L 0 ${VIEW_HEIGHT} Z`;
const INITIAL_ECHO = smoothPath(EMPTY_LEVELS, 0.72, 9);

/** Sóng ASCII nhận trực tiếp mức âm thanh WASAPI loopback từ output Windows.
 *  Tự dừng hẳn vòng rAF khi sóng đã về phẳng (im lặng) để không ăn CPU/GPU nền. */
export function AsciiAudioWave() {
  const targetLevels = useRef<number[]>(Array(WIDTH).fill(0));
  const shownLevels = useRef<number[]>(Array(WIDTH).fill(0));
  const echoRef = useRef<SVGPathElement>(null);
  const fillRef = useRef<SVGPathElement>(null);
  const lineRef = useRef<SVGPathElement>(null);
  const startAnimationRef = useRef<() => void>(() => {});

  useEffect(() => {
    invoke("audio_set_active", { active: true }).catch(() => {});
    return () => {
      invoke("audio_set_active", { active: false }).catch(() => {});
    };
  }, []);

  useEffect(() => {
    let alive = true;
    let frame: number | null = null;

    const drawCurrent = () => {
      const shown = shownLevels.current;
      const path = smoothPath(shown);
      lineRef.current?.setAttribute("d", path);
      fillRef.current?.setAttribute("d", `${path} L ${VIEW_WIDTH} ${VIEW_HEIGHT} L 0 ${VIEW_HEIGHT} Z`);
      echoRef.current?.setAttribute("d", smoothPath(shown, 0.72, 9));
    };

    const animate = () => {
      frame = null;
      if (!alive || document.hidden) return;
      const shown = shownLevels.current;
      const target = targetLevels.current;
      let maxDelta = 0;
      for (let index = 0; index < shown.length; index += 1) {
        const diff = target[index] - shown[index];
        if (Math.abs(diff) <= SETTLE_EPSILON) {
          shown[index] = target[index];
        } else {
          shown[index] += diff * 0.16;
          const rem = Math.abs(target[index] - shown[index]);
          if (rem > maxDelta) maxDelta = rem;
        }
      }
      drawCurrent();
      if (maxDelta > SETTLE_EPSILON) {
        frame = window.requestAnimationFrame(animate);
      }
    };

    const startAnimation = () => {
      if (!alive || document.hidden || frame !== null) return;
      frame = window.requestAnimationFrame(animate);
    };
    startAnimationRef.current = startAnimation;

    return () => {
      alive = false;
      startAnimationRef.current = () => {};
      if (frame !== null) window.cancelAnimationFrame(frame);
    };
  }, []);

  useEffect(() => {
    let alive = true;
    let pending = false;
    let timer: number | null = null;

    const scheduleNext = (delayMs: number) => {
      if (!alive) return;
      timer = window.setTimeout(tick, delayMs);
    };

    const tick = () => {
      timer = null;
      if (!alive) return;
      if (document.hidden) {
        scheduleNext(SILENT_POLL_MS);
        return;
      }
      if (pending) return;
      pending = true;
      invoke<AudioLevels>("audio_levels")
        .then((next) => {
          if (!alive) return;
          const nextArr = Array.from({ length: WIDTH }, (_, index) => next.levels[index] ?? 0);
          targetLevels.current = nextArr;
          const shown = shownLevels.current;
          let activeAudio = false;
          let needsAnimate = false;
          for (let i = 0; i < WIDTH; i += 1) {
            if (nextArr[i] > 0) activeAudio = true;
            if (Math.abs(nextArr[i] - shown[i]) > SETTLE_EPSILON) needsAnimate = true;
          }
          if (needsAnimate) startAnimationRef.current();
          scheduleNext(activeAudio ? ACTIVE_POLL_MS : SILENT_POLL_MS);
        })
        .catch(() => {
          scheduleNext(SILENT_POLL_MS);
        })
        .finally(() => {
          pending = false;
        });
    };

    tick();
    return () => {
      alive = false;
      if (timer !== null) window.clearTimeout(timer);
    };
  }, []);

  return (
    <div className="sysfetch-wave" aria-label="System audio waveform">
      <svg viewBox={`0 0 ${VIEW_WIDTH} ${VIEW_HEIGHT}`} preserveAspectRatio="none" role="img">
        <defs>
          <linearGradient id="sysfetch-wave-fill" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stopColor="currentColor" stopOpacity="0.36" />
            <stop offset="100%" stopColor="currentColor" stopOpacity="0.02" />
          </linearGradient>
        </defs>
        <path ref={echoRef} className="sysfetch-wave-echo" d={INITIAL_ECHO} />
        <path ref={fillRef} className="sysfetch-wave-fill" d={INITIAL_FILL} />
        <path ref={lineRef} className="sysfetch-wave-line" d={INITIAL_PATH} />
      </svg>
    </div>
  );
}
