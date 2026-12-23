//! Colours. The category and series colours were checked for colour-blind separation in both themes.

/// `0xAARRGGBB`
pub type Color = u32;

pub struct Theme {
    pub window: Color,
    pub panel: Color,
    pub raised: Color,
    pub hover: Color,
    pub border: Color,
    pub text: Color,
    pub muted: Color,
    pub accent: Color,
    pub accent_text: Color,
    pub bar: Color,
    pub selection: Color,
    pub danger: Color,
    pub good: Color,
    pub grid: Color,
    pub track: Color,
    pub band: Color,
    pub category: [Color; 8],
    /// The last one is for "everything else".
    pub series: [Color; 8],
    pub folder: Color,
    pub folder_alt: Color,
    pub dark: bool,
}

pub static DARK: Theme = Theme {
    window: 0xFF14181B,
    panel: 0xFF1A1F23,
    raised: 0xFF22292E,
    hover: 0xFF2A3238,
    border: 0xFF2D353B,
    text: 0xFFE9EEEC,
    muted: 0xFF97A5A3,
    accent: 0xFF3DBB86,
    accent_text: 0xFF0B1F16,
    bar: 0xFF2F8F69,
    selection: 0xFF24473A,
    danger: 0xFFEB6263,
    good: 0xFF3DBB86,
    grid: 0xFF262D32,
    track: 0xFF303940,
    band: 0xFF20272C,
    category: [0xFF338CED, 0xFFE76624, 0xFF00A888, 0xFFD28E05, 0xFFE24D8B, 0xFF0AAC23, 0xFF9887EF, 0xFF7C8A91],
    series: [0xFF338CED, 0xFFE76624, 0xFF00A888, 0xFFD28E05, 0xFFE24D8B, 0xFF0AAC23, 0xFF9887EF, 0xFF6C787F],
    folder: 0xFF2B333A,
    folder_alt: 0xFF36404A,
    dark: true,
};

pub static LIGHT: Theme = Theme {
    window: 0xFFF1F5F3,
    panel: 0xFFFFFFFF,
    raised: 0xFFFFFFFF,
    hover: 0xFFE8EFEB,
    border: 0xFFD9E2DD,
    text: 0xFF1A2421,
    muted: 0xFF5C6B66,
    accent: 0xFF178059,
    accent_text: 0xFFFFFFFF,
    bar: 0xFF7CCBAA,
    selection: 0xFFD3EEE2,
    danger: 0xFFC93435,
    good: 0xFF13744F,
    grid: 0xFFE9EFEC,
    track: 0xFFE1E9E5,
    band: 0xFFEFF4F1,
    category: [0xFF257DE0, 0xFFF47230, 0xFF00B894, 0xFFF2A600, 0xFFEE7FAC, 0xFF008A17, 0xFF6A4CE2, 0xFF93A19C],
    series: [0xFF257DE0, 0xFFF47230, 0xFF00B894, 0xFFF2A600, 0xFFEE7FAC, 0xFF008A17, 0xFF6A4CE2, 0xFFA5B1AD],
    folder: 0xFFDDE5E1,
    folder_alt: 0xFFCCD7D2,
    dark: false,
};

pub fn with_alpha(c: Color, a: f32) -> Color {
    c & 0xFF_FFFF | ((a.clamp(0.0, 1.0) * 255.0 + 0.5) as u32) << 24
}

pub fn mix(a: Color, b: Color, t: f32) -> Color {
    (0..32).step_by(8).fold(0, |all, s| {
        let (x, y) = ((a >> s & 255) as f32, (b >> s & 255) as f32);
        all | ((x + (y - x) * t + 0.5) as u32) << s
    })
}

/// Black or white, whichever reads better on `c`.
pub fn ink_on(c: Color) -> Color {
    let linear = |shift: u32| {
        let f = (c >> shift & 255) as f32 / 255.0;
        if f <= 0.04045 { f / 12.92 } else { ((f + 0.055) / 1.055).powf(2.4) }
    };
    let l = 0.2126 * linear(16) + 0.7152 * linear(8) + 0.0722 * linear(0);
    if (l + 0.05) * (l + 0.05) > 1.05 * 0.058 { 0xFF101417 } else { 0xFFFFFFFF }
}
