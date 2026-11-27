pub const FONT_UMEPLUS: &[u8] = include_bytes!("../../../../system/fonts/umeplus-p-gothic.ttf");
pub const LOGO_PNG: &[u8] = include_bytes!("../../../../system/images/mmologo.png");
pub const LOADING_PNG: &[u8] = include_bytes!("../../../../system/images/loading.png");
pub const SHADOW_TGA: &[u8] = include_bytes!("../../../../system/textures/shadow.tga");

pub const TOON_TEXTURES: [&[u8]; 10] = [
    include_bytes!("../../../../system/textures/toon01.bmp"),
    include_bytes!("../../../../system/textures/toon02.bmp"),
    include_bytes!("../../../../system/textures/toon03.bmp"),
    include_bytes!("../../../../system/textures/toon04.bmp"),
    include_bytes!("../../../../system/textures/toon05.bmp"),
    include_bytes!("../../../../system/textures/toon06.bmp"),
    include_bytes!("../../../../system/textures/toon07.bmp"),
    include_bytes!("../../../../system/textures/toon08.bmp"),
    include_bytes!("../../../../system/textures/toon09.bmp"),
    include_bytes!("../../../../system/textures/toon10.bmp"),
];

pub const DEFAULT_INFO_JSON: &str = include_str!("../../../../system/default.info.json");
pub const LANG_EN_JSON: &str = include_str!("../../../../system/languages/en.json");
pub const LANG_JP_JSON: &str = include_str!("../../../../system/languages/jp.json");
pub const MMO_JS: &str = include_str!("../../../../system/js/mmo.js");
pub const SUGAR_JS: &str = include_str!("../../../../system/js/sugar-1.4.1.min.js");
