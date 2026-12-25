//! Eski çizimlerdeki (WMF) tek baytlık yazı: harf takımının numarası → Windows kod sayfası. Tablolar
//! 0x80–0xFF arasıdır; tanımsız yerler U+FFFD'dir.

const WESTERN: &str = "€�‚ƒ„…†‡ˆ‰Š‹Œ�Ž��‘’“”•–—˜™š›œ�žŸ\u{a0}¡¢£¤¥¦§¨©ª«¬\u{ad}®¯°±²³´µ¶·¸¹º»¼½¾¿ÀÁÂÃÄÅÆÇÈÉÊËÌÍÎÏÐÑÒÓÔÕÖ×ØÙÚÛÜÝÞßàáâãäåæçèéêëìíîïðñòóôõö÷øùúûüýþÿ";
const TURKISH: &str = "€�‚ƒ„…†‡ˆ‰Š‹Œ����‘’“”•–—˜™š›œ��Ÿ\u{a0}¡¢£¤¥¦§¨©ª«¬\u{ad}®¯°±²³´µ¶·¸¹º»¼½¾¿ÀÁÂÃÄÅÆÇÈÉÊËÌÍÎÏĞÑÒÓÔÕÖ×ØÙÚÛÜİŞßàáâãäåæçèéêëìíîïğñòóôõö÷øùúûüışÿ";
const CENTRAL: &str = "€�‚�„…†‡�‰Š‹ŚŤŽŹ�‘’“”•–—�™š›śťžź\u{a0}ˇ˘Ł¤Ą¦§¨©Ş«¬\u{ad}®Ż°±˛ł´µ¶·¸ąş»Ľ˝ľżŔÁÂĂÄĹĆÇČÉĘËĚÍÎĎĐŃŇÓÔŐÖ×ŘŮÚŰÜÝŢßŕáâăäĺćçčéęëěíîďđńňóôőö÷řůúűüýţ˙";
const CYRILLIC: &str = "ЂЃ‚ѓ„…†‡€‰Љ‹ЊЌЋЏђ‘’“”•–—�™љ›њќћџ\u{a0}ЎўЈ¤Ґ¦§Ё©Є«¬\u{ad}®Ї°±Ііґµ¶·ё№є»јЅѕїАБВГДЕЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯабвгдежзийклмнопрстуфхцчшщъыьэюя";
const GREEK: &str = "€�‚ƒ„…†‡�‰�‹�����‘’“”•–—�™�›����\u{a0}΅Ά£¤¥¦§¨©�«¬\u{ad}®―°±²³΄µ¶·ΈΉΊ»Ό½ΎΏΐΑΒΓΔΕΖΗΘΙΚΛΜΝΞΟΠΡ�ΣΤΥΦΧΨΩΪΫάέήίΰαβγδεζηθικλμνξοπρςστυφχψωϊϋόύώ�";
const BALTIC: &str = "€�‚�„…†‡�‰�‹�¨ˇ¸�‘’“”•–—�™�›�¯˛�\u{a0}�¢£¤�¦§Ø©Ŗ«¬\u{ad}®Æ°±²³´µ¶·ø¹ŗ»¼½¾æĄĮĀĆÄÅĘĒČÉŹĖĢĶĪĻŠŃŅÓŌÕÖ×ŲŁŚŪÜŻŽßąįāćäåęēčéźėģķīļšńņóōõö÷ųłśūüżž˙";

/// `charset`: `LOGFONT`taki harf takımı. Bilinmeyen takım Batı Avrupa sayılır.
pub(super) fn decode(bytes: &[u8], charset: u8) -> String {
    let table = match charset {
        161 => GREEK,
        162 => TURKISH,
        186 => BALTIC,
        204 => CYRILLIC,
        238 => CENTRAL,
        _ => WESTERN,
    };
    let upper: Vec<char> = table.chars().collect();
    bytes
        .iter()
        .map(|b| match b.checked_sub(0x80) {
            Some(i) => upper.get(usize::from(i)).copied().unwrap_or('\u{fffd}'),
            None => char::from(*b),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_follow_their_set() {
        let turkish = decode(b"\xDE\xFD\xF0\xDD \x93a\x94 \x80", 162);
        assert_eq!(turkish, "Şığİ “a” €");
        assert_eq!(decode(b"\xDE\xFD", 0), "Þý");
        assert_eq!(decode(b"\xCF\xF0\xE8", 204), "При");
        assert_eq!(decode(b"\xB3\xF3\xBF", 238), "łóż");
        assert_eq!(decode(b"\xC1\xE8", 161), "Αθ");
        for t in [WESTERN, TURKISH, CENTRAL, CYRILLIC, GREEK, BALTIC] {
            assert_eq!(t.chars().count(), 128);
        }
    }
}
