//! Windows code pages as text decoders, for files that are not UTF-8.

use encoding_rs::Encoding;

/// The decoder for a Windows code page number; Western European (1252) for the ones
/// there is no table for (the old DOS pages included).
pub fn for_code_page(code_page: u32) -> &'static Encoding {
    use encoding_rs::*;
    match code_page {
        874 => WINDOWS_874,
        932 => SHIFT_JIS,
        936 | 54936 => GB18030,
        949 => EUC_KR,
        950 => BIG5,
        1250 => WINDOWS_1250,
        1251 => WINDOWS_1251,
        1253 => WINDOWS_1253,
        1254 => WINDOWS_1254,
        1255 => WINDOWS_1255,
        1256 => WINDOWS_1256,
        1257 => WINDOWS_1257,
        1258 => WINDOWS_1258,
        10000 => MACINTOSH,
        20866 => KOI8_R,
        65001 => UTF_8,
        _ => WINDOWS_1252,
    }
}
