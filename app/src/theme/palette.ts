/**
 * Sinh toàn bộ màu của app từ một màu gốc lấy ra từ ảnh nền.
 *
 * Hai vùng, hai độ bão hoà, **cùng một tonal palette** (chỉ thị U3):
 *   - chrome  — lấy thẳng từ MaterialDynamicColors, chroma nguyên bản, dịu
 *   - terminal — dựng lại từ HCT với chroma nhân `termChroma`, rực rỡ
 *
 * Không hex nào viết tay ngoài `FALLBACK_SEED`, dùng khi không đọc được ảnh nền.
 */
import {
  DynamicScheme,
  Hct,
  MaterialDynamicColors,
  SchemeContent,
  SchemeExpressive,
  SchemeMonochrome,
  SchemeNeutral,
  SchemeTonalSpot,
  SchemeVibrant,
  TonalPalette,
  Variant,
  hexFromArgb,
} from "@material/material-color-utilities";

/**
 * Cách chọn hướng chia khi *thêm* một block mới (dock, bảng lệnh, Ctrl+Shift+D).
 * Không đụng tới Ctrl+Shift+E / Ctrl+Shift+O — hai phím đó là chỉ định tay, luôn nghe lời.
 *
 * `spiral`  — xen kẽ ngang/dọc theo số block đang có, luôn cắt block vừa mở: block cuốn
 *             vào nhau thành hình xoắn ốc, giống layout dwindle của Hyprland.
 * `dwindle` — cắt theo cạnh dài của block đang chọn. Tự sửa sai khi cửa sổ đổi tỉ lệ,
 *             nhưng vòng xoắn không đều bằng.
 * `manual`  — luôn chia sang phải, đúng như bản cũ.
 */
export type LayoutMode = "spiral" | "dwindle" | "manual";

/**
 * Màu của app đến từ đâu.
 *
 * `brand`     — bảng màu Tethys: teal và navy đo thẳng từ logo. Mở app lên là ra đúng
 *               nhận diện, không phụ thuộc máy ai đang chạy.
 * `wallpaper` — Material You cổ điển: trích màu gốc từ ảnh nền desktop. Đây là hành vi
 *               của các phase trước, giữ nguyên vì nó vẫn là thứ nhiều người muốn.
 */
export type ColorSource = "brand" | "wallpaper" | "preset";

export type PresetId =
  | "deep-ocean"
  | "sakura-mist"
  | "dracula-neon"
  | "nordic-frost"
  | "cyber-monokai"
  | "obsidian-minimal";

export type ColorPreset = {
  id: PresetId;
  name: string;
  seed: number;
  hex: string;
  description: string;
  scheme: SchemeName;
};

export const COLOR_PRESETS: ColorPreset[] = [
  {
    id: "deep-ocean",
    name: "Deep Ocean",
    seed: 0xff88c9ea,
    hex: "#88c9ea",
    description: "Cool marine depths and luminescent cyan tides",
    scheme: "Vibrant",
  },
  {
    id: "sakura-mist",
    name: "Sakura Mist",
    seed: 0xffff9aaf,
    hex: "#ff9aaf",
    description: "Delicate blossom pink with ethereal glow",
    scheme: "Expressive",
  },
  {
    id: "dracula-neon",
    name: "Dracula Neon",
    seed: 0xffbd93f9,
    hex: "#bd93f9",
    description: "Vivid gothic purple and electro-fluorescent accents",
    scheme: "Vibrant",
  },
  {
    id: "nordic-frost",
    name: "Nordic Frost",
    seed: 0xff88c0d0,
    hex: "#88c0d0",
    description: "Arctic cold teal and clean crystalline minimalism",
    scheme: "Content",
  },
  {
    id: "cyber-monokai",
    name: "Cyber Monokai",
    seed: 0xffa6e22e,
    hex: "#a6e22e",
    description: "Legendary hacker neon lime with high-octane contrast",
    scheme: "Vibrant",
  },
  {
    id: "obsidian-minimal",
    name: "Obsidian Minimal",
    seed: 0xff14b8a6,
    hex: "#14b8a6",
    description: "Sleek obsidian black accented with surgical titanium teal",
    scheme: "TonalSpot",
  },
];

/**
 * Bề mặt phẳng hay bề mặt kính.
 *
 * `flat`  — bề mặt đặc, viền rõ, không blur, không ảnh nền. Đây là ngôn ngữ của logo:
 *           mảng màu phẳng cạnh sắc, không có lớp nào giả vờ là thuỷ tinh.
 * `glass` — chrome mờ nhìn xuyên xuống ảnh nền, đúng như bản trước.
 *
 * Nằm cạnh `blurEffects` nhưng khác nghĩa: `blurEffects` là công tắc *hiệu năng* (tắt blur
 * mà vẫn giữ nền trong), còn đây là lựa chọn *thẩm mỹ* (bề mặt đặc hẳn).
 */
export type SurfaceStyle = "flat" | "glass";

export type SchemeName =
  | "TonalSpot"
  | "Vibrant"
  | "Expressive"
  | "Neutral"
  | "Content"
  | "Monochrome";

export type ThemeOptions = {
  /** Đánh dấu cấu hình đã đi qua lần đổi mặc định sang nền kính + wallpaper. */
  appearanceVersion: number;
  /** Xem `ColorSource`. */
  colorSource: ColorSource;
  /** Curated preset ID khi chọn colorSource === 'preset'. */
  colorPreset?: PresetId;
  /** Xem `SurfaceStyle`. */
  surfaceStyle: SurfaceStyle;
  /** Chỉ có tác dụng khi `colorSource` là `wallpaper`. */
  scheme: SchemeName;
  dark: boolean;
  /** -1 … 1 theo quy ước M3. 0 là tương phản chuẩn. */
  contrast: number;
  /** Hệ số chroma cho vùng terminal. 1 = giống chrome. */
  termChroma: number;
  /** Độ đục nền terminal, 0,3…1. 1 = đặc hẳn, không thấy ảnh nền. */
  termOpacity: number;
  /** Cỡ chữ terminal (px). */
  terminalFontSize?: number;
  /** Kiểu con trỏ terminal. */
  terminalCursorStyle?: "block" | "underline" | "bar";
  /** Số dòng output mỗi terminal giữ lại; giới hạn này chặn RAM tăng theo phiên dài. */
  terminalScrollback: number;
  /** Kéo hue ANSI về phía màu gốc bao nhiêu phần (0 = giữ nguyên nghĩa ANSI). */
  harmonize: number;
  /**
   * Dock tự ẩn, chỉ hiện khi đưa chuột xuống mép dưới.
   *
   * Không phải màu, nhưng nằm ở đây vì đây là túi tuỳ chọn *được lưu* — cả cụm đi chung
   * vào `theme_opts` của `storage.rs`, thêm khoá mới không phải sửa struct bên Rust.
   */
  dockAutoHide: boolean;
  /** Dock Typing Ghost Mode & Safe Bottom Inset. */
  dockAntiOcclusion?: boolean;
  /** Thanh workspace thu vào mép trên, rê chuột lên mép để gọi lại. */
  navAutoHide: boolean;
  /** Acrylic/Mica of the native Windows frame. */
  windowVibrancy: boolean;
  /** CSS backdrop blur for chrome and translucent terminal panels. */
  blurEffects: boolean;
  /** Xem `LayoutMode`. */
  layoutMode: LayoutMode;
  /**
   * App giành `Ctrl+T` / `Ctrl+W` để mở và đóng block, kiểu tab trình duyệt.
   *
   * Có đánh đổi thật: tắt thì shell nhận lại chúng — `Ctrl+W` là xoá lùi một từ của
   * PSReadLine, `Ctrl+T` là đảo hai ký tự. Vì thế nó là công tắc, không phải mặc định cứng.
   */
  tabShortcuts: boolean;
  /**
   * `Alt+1…9` nhảy thẳng tới workspace; `Alt+T/W` tạo và đóng workspace.
   *
   * Cũng là công tắc vì lý do y hệt `tabShortcuts`: `Alt+<số>` là meta-số của readline, và
   * vài TUI dùng nó làm đối số lặp. App giành trước thì shell không thấy nữa.
   */
  workspaceAltKeys: boolean;
  /** Ảnh nền riêng của app; rỗng nghĩa là dùng wallpaper Desktop hiện tại. */
  wallpaperPath: string;
  /** Ảnh thay thế logo chữ trong panel sysfetch; rỗng nghĩa là dùng logo BINBOX mặc định. */
  sysfetchLogoPath: string;
};

/** Mặc định lấy từ `ui-demo/index.html`, nơi các con số này được kéo thử bằng tay. */
export const DEFAULTS: ThemeOptions = {
  appearanceVersion: 9,
  // BinBox Studio mặc định phong cách Dark Minimalist / Monochrome:
  // Nền đen sâu (#0a0a0a), viền xám kim loại metallic, chữ & icon trắng tương phản cao.
  colorSource: "brand",
  colorPreset: "deep-ocean",
  surfaceStyle: "flat",
  scheme: "Monochrome",
  dark: true,
  contrast: 0.15,
  termChroma: 1.7,
  harmonize: 0.0,
  termOpacity: 1.0,
  terminalFontSize: 13,
  terminalCursorStyle: "block",
  terminalScrollback: 5000,
  dockAutoHide: false,
  dockAntiOcclusion: true,
  navAutoHide: false,
  windowVibrancy: true,
  blurEffects: true,
  layoutMode: "spiral",
  tabShortcuts: true,
  workspaceAltKeys: true,
  wallpaperPath: "",
  sysfetchLogoPath: "",
};

/** Biên độ cho phép của `termOpacity`. Dưới 0,3 thì chữ nằm trên ảnh nền, không đọc nổi. */
export const TERM_OPACITY_MIN = 0.3;
export const TERM_OPACITY_MAX = 1;

/* ──────────────────────────────────────────────────────────────────────────
   Bảng màu thương hiệu

   Ba hằng dưới đây là **những hex duy nhất được phép tồn tại trong toàn bộ app** — kể cả
   `App.css` cũng không được có dấu `#` nào. Chúng hợp lệ vì chúng không phải "màu ai đó
   thấy đẹp": chúng là ba màu đo trực tiếp từ file logo (lượng tử hoá về 64×64, lấy ba cụm
   đông nhất), tức là dữ liệu chứ không phải thị hiếu. Mọi màu khác trong app phải sinh ra
   từ ba con số này hoặc từ ảnh nền.
   ────────────────────────────────────────────────────────────────────────── */

/** Typography & emblem: Trắng sáng tương phản cao (#FFFFFF). */
export const BRAND_WHITE = 0xffffffff;
/** Nền đen sâu chuẩn BinBox Studio (#0a0a0a). */
export const BRAND_BLACK = 0xff0a0a0a;
/** Xám kim loại metallic viền và điểm nhấn (#3a424e). */
export const BRAND_METALLIC = 0xff3a424e;

export const BRAND_TEAL = BRAND_WHITE;
export const BRAND_NAVY = BRAND_BLACK;
export const BRAND_MIST = BRAND_WHITE;

/** Chỉ dùng khi không đọc nổi ảnh nền — rơi về sắc xám bạc trung tính thanh lịch. */
export const FALLBACK_SEED = 0xffe0e0e0;

const SCHEMES = {
  TonalSpot: SchemeTonalSpot,
  Vibrant: SchemeVibrant,
  Expressive: SchemeExpressive,
  Neutral: SchemeNeutral,
  Content: SchemeContent,
  Monochrome: SchemeMonochrome,
} as const;

/** Only restore supported fields; JSON on disk is not a typed ThemeOptions object. */
export function restoreTheme(value: unknown): ThemeOptions {
  const opts = { ...DEFAULTS };
  if (!value || typeof value !== "object") return opts;
  const saved = value as Record<string, unknown>;
  for (const key of Object.keys(opts) as (keyof ThemeOptions)[]) {
    const field = saved[key];
    if (typeof opts[key] === "boolean" && typeof field === "boolean") {
      Object.assign(opts, { [key]: field });
    }
  }
  const number = (key: keyof ThemeOptions, min: number, max: number) => {
    const v = saved[key];
    return typeof v === "number" && Number.isFinite(v)
      ? Math.max(min, Math.min(max, v)) : Number(DEFAULTS[key]);
  };
  opts.contrast = number("contrast", -1, 1);
  opts.termOpacity = number("termOpacity", TERM_OPACITY_MIN, TERM_OPACITY_MAX);
  opts.termChroma = number("termChroma", 1, 2.5);
  opts.harmonize = number("harmonize", 0, 1);
  opts.terminalFontSize = Math.round(number("terminalFontSize", 11, 20));
  opts.terminalScrollback = Math.round(number("terminalScrollback", 1000, 20000));
  for (const key of ["wallpaperPath", "sysfetchLogoPath"] as const) {
    if (typeof saved[key] === "string") opts[key] = saved[key];
  }
  const { colorSource, surfaceStyle, scheme, layoutMode, terminalCursorStyle } = saved;
  if (colorSource === "brand" || colorSource === "preset" || colorSource === "wallpaper") opts.colorSource = colorSource;
  opts.colorPreset = COLOR_PRESETS.find((p) => p.id === saved.colorPreset)?.id ?? DEFAULTS.colorPreset;
  if (surfaceStyle === "glass" || surfaceStyle === "flat") opts.surfaceStyle = surfaceStyle;
  if (typeof scheme === "string" && Object.prototype.hasOwnProperty.call(SCHEMES, scheme)) opts.scheme = scheme as SchemeName;
  if (layoutMode === "spiral" || layoutMode === "dwindle" || layoutMode === "manual") opts.layoutMode = layoutMode;
  if (terminalCursorStyle === "block" || terminalCursorStyle === "bar" || terminalCursorStyle === "underline") {
    opts.terminalCursorStyle = terminalCursorStyle;
  }
  if (typeof saved.appearanceVersion !== "number" || saved.appearanceVersion < 9) {
    // Preserve the v9 monochrome migration without discarding keyboard or editor settings.
    Object.assign(opts, { colorSource: "brand", surfaceStyle: "flat", scheme: "Monochrome", dark: true,
      contrast: 0.15, termChroma: 1, termOpacity: 1, dockAutoHide: false, navAutoHide: false });
  }
  return opts;
}

/** Bảng màu Material You dựng từ một màu gốc bất kỳ — đường đi của chế độ `wallpaper`. */
export function buildScheme(seed: number, o: ThemeOptions): DynamicScheme {
  const Ctor = SCHEMES[o.scheme];
  return new Ctor(Hct.fromInt(seed), o.dark, o.contrast);
}

/**
 * Bảng màu thương hiệu BinBox Studio: Phong cách Dark Minimalist / Monochrome
 * Nền đen sâu (#0a0a0a - #121212), viền xám kim loại Metallic Gray, chữ & icon trắng tương phản cao.
 */
export function buildBrandScheme(o: ThemeOptions): DynamicScheme {
  const white = Hct.fromInt(BRAND_WHITE);
  const metallic = Hct.fromInt(BRAND_METALLIC);
  return new DynamicScheme({
    sourceColorHct: white,
    variant: Variant.MONOCHROME,
    contrastLevel: Math.max(-0.5, Math.min(1, o.contrast)),
    isDark: o.dark,
    primaryPalette: TonalPalette.fromHueAndChroma(0, 0),
    secondaryPalette: TonalPalette.fromHueAndChroma(metallic.hue, 4),
    tertiaryPalette: TonalPalette.fromHueAndChroma(metallic.hue, 8),
    neutralPalette: TonalPalette.fromHueAndChroma(0, 0),
    neutralVariantPalette: TonalPalette.fromHueAndChroma(metallic.hue, 6),
  });
}

/**
 * Một cửa duy nhất cho cả hai nguồn màu. Mọi nơi trong app phải gọi hàm này, không gọi
 * thẳng `buildScheme` — nếu không thì đổi nguồn màu ở Cài đặt sẽ chỉ đổi được một nửa app.
 */
export function resolveScheme(seed: number, o: ThemeOptions): DynamicScheme {
  if (o.colorSource === "brand") {
    return buildBrandScheme(o);
  }
  if (o.colorSource === "preset") {
    const preset = COLOR_PRESETS.find((p) => p.id === o.colorPreset) ?? COLOR_PRESETS[0];
    return buildScheme(preset.seed, { ...o, scheme: preset.scheme });
  }
  return buildScheme(seed, o);
}

/** Giữ nguyên hue và tone, chỉ kéo chroma. Đây là chỗ terminal tách khỏi chrome. */
function boost(argb: number, k: number): number {
  if (k === 1) return argb;
  const h = Hct.fromInt(argb);
  return Hct.from(h.hue, h.chroma * k, h.tone).toInt();
}

/**
 * ARGB + alpha → `#rrggbbaa`.
 *
 * Cả CSS lẫn xterm đều đọc được hex 8 số, nên một chuỗi duy nhất dùng được ở cả hai nơi —
 * khỏi phải sinh riêng một dạng `rgba()` cho CSS.
 */
function hexWithAlpha(argb: number, alpha: number): string {
  const a = Math.round(Math.min(1, Math.max(0, alpha)) * 255);
  return hexFromArgb(argb) + a.toString(16).padStart(2, "0");
}

/** Các role M3 app thực sự dùng. Thêm role nào thì thêm ở đây, đừng viết hex ở CSS. */
const ROLES = [
  "background",
  "onBackground",
  "surface",
  "surfaceDim",
  "surfaceBright",
  "surfaceContainerLowest",
  "surfaceContainerLow",
  "surfaceContainer",
  "surfaceContainerHigh",
  "surfaceContainerHighest",
  "onSurface",
  "surfaceVariant",
  "onSurfaceVariant",
  "outline",
  "outlineVariant",
  "primary",
  "onPrimary",
  "primaryContainer",
  "onPrimaryContainer",
  "secondary",
  "onSecondary",
  "secondaryContainer",
  "onSecondaryContainer",
  "tertiary",
  "onTertiary",
  "tertiaryContainer",
  "onTertiaryContainer",
  "error",
  "onError",
  "errorContainer",
  "onErrorContainer",
  "inverseSurface",
  "inverseOnSurface",
  "scrim",
] as const;

const kebab = (s: string) => s.replace(/[A-Z]/g, (c) => "-" + c.toLowerCase());

export function chromeVars(s: DynamicScheme): Record<string, string> {
  const out: Record<string, string> = {};
  for (const role of ROLES) {
    const dc = (MaterialDynamicColors as unknown as Record<string, { getArgb(x: DynamicScheme): number }>)[role];
    if (dc) out["--ui-" + kebab(role)] = hexFromArgb(dc.getArgb(s));
  }

  // Tinted Glass (surface container tinted with theme hue) and Tinted Typography (soft tinted white)
  const surfaceArgb = MaterialDynamicColors.surfaceContainerLow.getArgb(s);
  const onSurfaceArgb = MaterialDynamicColors.onSurface.getArgb(s);
  out["--ui-tinted-glass"] = hexWithAlpha(surfaceArgb, 0.65);
  out["--ui-tinted-text"] = hexFromArgb(onSurfaceArgb);

  return out;
}

/** Hue giữ nghĩa ANSI, nhưng kéo một phần về phía màu gốc để không lạc quẻ với UI. */
export function harmonizeHue(h: number, seedHue: number, amt: number): number {
  const d = ((seedHue - h + 540) % 360) - 180;
  return (h + d * amt + 360) % 360;
}

const ANSI_HUE: Record<string, number> = {
  red: 25,
  green: 145,
  yellow: 95,
  blue: 255,
  magenta: 320,
  cyan: 200,
};

export type AnsiColors = Record<string, string>;

/**
 * 16 màu ANSI sinh từ chính tonal palette, không bảng màu chôn cứng.
 * black/white lấy từ neutral và neutral-variant nên nền terminal luôn ăn nhập với chrome.
 */
export function ansiColors(s: DynamicScheme, o: ThemeOptions): AnsiColors {
  const seedHue = Hct.fromInt(s.sourceColorArgb).hue;
  const primaryChroma = Hct.fromInt(s.primaryPalette.tone(o.dark ? 80 : 40)).chroma;
  // Giữ màu ANSI có độ bão hoà rõ ràng ở chế độ Brand (chrome đơn sắc chroma=0) để
  // git diff / log lỗi / syntax vẫn phân biệt màu sắc và slider ANSI Chroma/Harmonize hoạt động.
  const floorChroma = o.colorSource === "wallpaper" && o.scheme === "Monochrome" ? 0 : 28;
  const baseChroma = Math.max(floorChroma, primaryChroma) * o.termChroma;
  const [tNormal, tBright] = o.dark ? [72, 84] : [46, 58];

  const out: AnsiColors = {};
  for (const [name, hue] of Object.entries(ANSI_HUE)) {
    const h = harmonizeHue(hue, seedHue, o.harmonize);
    out[name] = hexFromArgb(Hct.from(h, baseChroma, tNormal).toInt());
    out["bright" + name[0].toUpperCase() + name.slice(1)] = hexFromArgb(
      Hct.from(h, baseChroma, tBright).toInt(),
    );
  }
  // Hai đầu thang xám: theo nền chứ không theo hue nào.
  const [tBlack, tBrBlack, tWhite, tBrWhite] = o.dark ? [16, 34, 86, 96] : [28, 44, 92, 100];
  out.black = hexFromArgb(s.neutralPalette.tone(tBlack));
  out.brightBlack = hexFromArgb(s.neutralPalette.tone(tBrBlack));
  out.white = hexFromArgb(s.neutralVariantPalette.tone(tWhite));
  out.brightWhite = hexFromArgb(s.neutralVariantPalette.tone(tBrWhite));
  return out;
}

export function terminalVars(s: DynamicScheme, o: ThemeOptions): Record<string, string> {
  const k = o.termChroma;
  const bg = MaterialDynamicColors.surfaceContainerLowest.getArgb(s);
  const fg = MaterialDynamicColors.onSurface.getArgb(s);
  const cursor = boost(MaterialDynamicColors.primary.getArgb(s), k);
  // Selection phải nổi rõ trên cả wallpaper lẫn nền terminal đục. `secondaryContainer`
  // hợp với chrome nhưng thường quá gần `surfaceContainerLowest`, nhất là palette xanh
  // tối; dùng cặp primary/onPrimary đảm bảo chính Material scheme đã chọn độ tương phản.
  const sel = MaterialDynamicColors.primary.getArgb(s);

  // Nền terminal *phải* đục theo `termOpacity`, còn lớp bên dưới nó là ảnh nền thật.
  // Ảnh đó phải mờ, nếu không chữ nằm đè lên chi tiết ảnh và mất đọc — nhưng bản mờ đã
  // được dựng sẵn một lần trong `useTheme.ts` và nằm ở `--wall-blur`, nên ở đây chỉ là
  // chọn dùng nó hay không. Đặc hẳn (1.0) thì `none`: không vẽ một tấm ảnh mà người dùng
  // không nhìn thấy một pixel nào (§7.7 điểm 3).
  // Bề mặt phẳng nghĩa là *đặc*, không có ngoại lệ: một terminal trong suốt giữa dàn panel
  // đục sẽ tố cáo ngay rằng "phẳng" chỉ là lớp sơn. Thanh Độ đục vì thế bị vô hiệu hoá ở
  // chế độ này (xem `SettingsModal`) thay vì im lặng không có tác dụng.
  const opacity =
    o.surfaceStyle === "flat"
      ? TERM_OPACITY_MAX
      : Math.min(TERM_OPACITY_MAX, Math.max(TERM_OPACITY_MIN, o.termOpacity));
  const out: Record<string, string> = {
    "--term-bg": hexWithAlpha(bg, opacity),
    "--term-opacity": String(opacity),
    "--term-glass": opacity >= 0.99 ? "none" : "var(--wall-blur, none)",
    "--term-fg": hexFromArgb(fg),
    "--term-cursor": hexFromArgb(cursor),
    "--term-selection": hexFromArgb(sel),
  };
  if (o.terminalFontSize) {
    out["--term-font-size"] = `${o.terminalFontSize}px`;
  }
  if (o.terminalCursorStyle) {
    out["--term-cursor-style"] = o.terminalCursorStyle;
  }
  for (const [name, hex] of Object.entries(ansiColors(s, o))) {
    out["--term-" + kebab(name)] = hex;
  }
  return out;
}

/** Object đưa thẳng vào `Terminal.options.theme`. Tên khoá là của xterm, không đổi được. */
export function xtermTheme(s: DynamicScheme, o: ThemeOptions) {
  const a = ansiColors(s, o);
  const selection = MaterialDynamicColors.primary.getArgb(s);
  return {
    // xterm **không** tô nền: lớp alpha duy nhất là `background: var(--term-bg)` của `.term`
    // trong CSS. Để xterm tô nữa thì hai lớp nhân nhau, và tệ hơn là chỗ lưới ký tự chia
    // không hết (dải thừa ở đáy và mép phải) không có canvas nên hụt hẳn lớp tô — nhìn ra
    // ngoài là một cái khung tối viền quanh terminal.
    background: "#00000000",
    foreground: hexFromArgb(MaterialDynamicColors.onSurface.getArgb(s)),
    cursor: hexFromArgb(boost(MaterialDynamicColors.primary.getArgb(s), o.termChroma)),
    cursorAccent: hexFromArgb(MaterialDynamicColors.onPrimary.getArgb(s)),
    selectionBackground: hexFromArgb(selection),
    selectionForeground: hexFromArgb(MaterialDynamicColors.onPrimary.getArgb(s)),
    // Khi terminal mất focus, vùng đã chọn vẫn phải nhìn ra được thay vì mờ gần như mất.
    selectionInactiveBackground: hexFromArgb(MaterialDynamicColors.primaryContainer.getArgb(s)),
    ...a,
  };
}

export function applyVars(vars: Record<string, string>) {
  const root = document.documentElement;
  for (const [k, v] of Object.entries(vars)) root.style.setProperty(k, v);
}

/**
 * Bảng màu cho các ô icon ở dock.
 *
 * Khi đọc được wallpaper, `sourceColors` là tối đa bảy cụm màu do Celebi lượng tử hoá và
 * Score xếp hạng. Dock giữ hue/chroma của các cụm đó rồi chỉ chuẩn hoá tone để icon luôn
 * rõ. Nếu ảnh chỉ có một vài màu phù hợp, các ô lặp lại chính bảng màu ấy với một dịch hue
 * rất nhỏ; như vậy dock hoà vào ảnh thay vì dựng một cầu vồng không tồn tại trong ảnh.
 * Nhánh brand/fallback vẫn sinh màu từ scheme vì lúc đó không có pixel wallpaper.
 */
type DockRampColor = { hue: number; chroma: number; tone: number };

/** Cắt vòng hue tại khoảng trống lớn nhất rồi nội suy thành số bước được yêu cầu. */
function dockColorRamp(colors: Hct[], seedHue: number, steps: number): DockRampColor[] {
  if (!colors.length) return [];
  const denominator = Math.max(1, steps - 1);

  if (colors.every((color) => color.chroma < 12)) {
    const muted = [...colors].sort((a, b) => a.tone - b.tone);
    return Array.from({ length: steps }, (_, i) => {
      const position = i * (muted.length - 1) / denominator;
      const left = muted[Math.floor(position)];
      const right = muted[Math.ceil(position)];
      const mix = position - Math.floor(position);
      return {
        hue: seedHue,
        chroma: left.chroma + (right.chroma - left.chroma) * mix,
        tone: left.tone + (right.tone - left.tone) * mix,
      };
    });
  }

  if (colors.length === 1) {
    const only = colors[0];
    const middle = denominator / 2;
    return Array.from({ length: steps }, (_, i) => ({
      hue: only.hue + (i - middle) * 5,
      chroma: only.chroma,
      tone: only.tone + (i - middle) * 1.5,
    }));
  }

  const sorted = [...colors].sort((a, b) => a.hue - b.hue);
  let largestGapAfter = 0;
  let largestGap = -1;
  for (let i = 0; i < sorted.length; i++) {
    const nextHue = i === sorted.length - 1 ? sorted[0].hue + 360 : sorted[i + 1].hue;
    const gap = nextHue - sorted[i].hue;
    if (gap > largestGap) {
      largestGap = gap;
      largestGapAfter = i;
    }
  }

  const ordered = Array.from({ length: sorted.length }, (_, i) => {
    const index = (largestGapAfter + 1 + i) % sorted.length;
    const color = sorted[index];
    return {
      hue: color.hue + (index <= largestGapAfter ? 360 : 0),
      chroma: color.chroma,
      tone: color.tone,
    };
  });

  return Array.from({ length: steps }, (_, i) => {
    const position = i * (ordered.length - 1) / denominator;
    const left = ordered[Math.floor(position)];
    const right = ordered[Math.ceil(position)];
    const mix = position - Math.floor(position);
    return {
      hue: left.hue + (right.hue - left.hue) * mix,
      chroma: left.chroma + (right.chroma - left.chroma) * mix,
      tone: left.tone + (right.tone - left.tone) * mix,
    };
  });
}

export function accentVars(
  s: DynamicScheme,
  o: ThemeOptions,
  sourceColors: number[] = [],
): Record<string, string> {
  const seedHue = Hct.fromInt(s.sourceColorArgb).hue;
  const celebiColors = sourceColors.map((color) => Hct.fromInt(color));
  // Năm màu đầu phủ toàn bộ cung màu vì dock hiện có đúng năm hành động. Hai màu sau là
  // điểm phụ cho panel dots; nếu nội suy thẳng bảy bước rồi chỉ dùng năm bước đầu, dock sẽ
  // bỏ mất một đầu bảng màu và hai nút đầu gần như cùng màu.
  const mainRamp = dockColorRamp(celebiColors, seedHue, 5);
  const detailRamp = dockColorRamp(celebiColors, seedHue, 7);
  const ramp = [...mainRamp, detailRamp[1], detailRamp[4]].filter(Boolean);
  const fallbackHues = [0, 38, 88, 148, 202, 272, 322];
  const surfaceTone = Hct.fromInt(MaterialDynamicColors.surfaceContainerHigh.getArgb(s)).tone;
  const vividTone = o.dark ? 54 : 46;
  // Kéo màu chính 24% về surface của dock sau khi đã chọn hue. Đây là bước làm dịu cuối,
  // không làm các màu chính nhập lại với nhau như giảm chroma ngay từ lúc chọn màu.
  const targetTone = surfaceTone + (vividTone - surfaceTone) * 0.76;

  const out: Record<string, string> = {};
  for (let i = 0; i < 7; i++) {
    const source = ramp[i];
    const hue = source
      ? source.hue % 360
      : harmonizeHue(fallbackHues[i], seedHue, o.harmonize * 0.5);
    const chroma = source
      ? Math.min(58, Math.max(8, source.chroma * 0.82))
      : Math.max(36, Hct.fromInt(s.primaryPalette.tone(o.dark ? 80 : 40)).chroma * 1.05);
    const normalizedTone = source ? source.tone * 0.12 + targetTone * 0.88 : targetTone;
    const tone = Math.min(targetTone + 4, Math.max(targetTone - 4, normalizedTone));
    const onTone = tone >= 55 ? 8 : 98;

    out[`--ui-accent-${i + 1}`] = hexFromArgb(Hct.from(hue, chroma, tone).toInt());
    out[`--ui-on-accent-${i + 1}`] = hexFromArgb(Hct.from(hue, chroma * 0.12, onTone).toInt());
  }
  return out;
}
