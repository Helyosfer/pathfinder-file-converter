//! Yazının dili, sık geçen küçük sözcüklerden. Word belgeye çoğu zaman yazının değil şablonun
//! dilini yazar ("en-US" işaretli Türkçe hikâye); telefon ise kitabı o dille seslendirir ve heceler.

use std::collections::HashMap;

/// Bakılacak en çok sözcük.
const SAMPLE: usize = 20_000;
/// Bundan kısa yazıdan dil çıkarılmaz.
const ENOUGH: usize = 40;

/// Dil kodu ve o dilde sık, akraba olmayan dillerde seyrek geçen küçük sözcükler (`fold` yazımıyla).
/// Birçok dilde çok sık geçen ("de", "la", "en", "o") hiçbirine yazılmaz.
const WORDS: &[(&str, &str)] = &[
    (
        "tr",
        "bir ve bu için ama gibi çok daha değil kadar sonra ben sen onu bana diye dedi \
         her şey ile olarak olan ise veya göre ancak kendi ilk var yok ayni arasinda \
         tarafindan diğer iki önce hiç bütün",
    ),
    (
        "az",
        "və bir bu üçün amma kimi çox daha nə deyil qədər sonra mən sən onu mənə deyə \
         dedi hər şey ilə olan isə görə onun olaraq tərəfindən haqqinda bütün əsas var \
         yox idi olub belə arasinda digər lakin",
    ),
    (
        "ku",
        "û di ji li bi ku ez ew min wê wî xwe jî bû dike tê nav gava ê vê lê ev yên yê \
         bo wekî piştî heye hatiye gelek kir dibe hemû pêk ser",
    ),
    (
        "en",
        "the and of to was that his her you with had for she he it not but is were said \
         from which this are they have their by be or who been would there what when",
    ),
    (
        "de",
        "und der die das nicht ich ist sie ein eine zu mit war den auf sich dem von er \
         im für als auch nach bei zum durch einer oder wird werden aus noch nur dass \
         wie",
    ),
    (
        "fr",
        "les et des une est dans qui pas pour vous je il elle sur avec était du à par \
         au sont ou plus ce ses aux mais cette nous être fait comme",
    ),
    (
        "es",
        "que el los las una con por para su era pero como más del lo había muy yo y al \
         fue esta también este sus sin cuando entre desde hasta donde porque",
    ),
    (
        "it",
        "che il di non una per con era sono gli della ma più anche lo come nel alla è \
         del delle dei sua suo questo nella dal ha ad cui",
    ),
    (
        "pt",
        "que não uma com para os ele ela mais mas era foi por como seu sua você do em \
         um dos ao são também pelo foram seus é quando até isso",
    ),
    (
        "nl",
        "het een van niet ik dat zijn was met op voor maar hij ze aan je is werd door \
         die uit bij als ook deze naar worden om wordt dan nog kan dit",
    ),
    (
        "ru",
        "и в не на что он она я с как это но был была его её а ты мы все по к для из о \
         от за у или то их при до также только же",
    ),
    (
        "ar",
        "في من على أن إلى كان ما لا هذا هو هي عن قال كل لم التي الذي مع ثم أو بين هذه \
         ذلك كما قد حيث خلال بعد حتى غير إلا كانت تم",
    ),
];

/// Kitaba kendi dilinde yazılan üç söz: içindekiler, kapak, başlangıç. Ayar penceresinde hazır duran
/// diller bilinir, ötekilerde İngilizcesi yazılır.
pub(super) fn words(lang: &str) -> [&'static str; 3] {
    match primary(lang).as_str() {
        "tr" => ["İçindekiler", "Kapak", "Başlangıç"],
        "ar" => ["المحتويات", "الغلاف", "البداية"],
        "az" => ["Mündəricat", "Üz qabığı", "Başlanğıc"],
        "de" => ["Inhalt", "Umschlag", "Anfang"],
        "es" => ["Índice", "Cubierta", "Inicio"],
        "fr" => ["Table des matières", "Couverture", "Début"],
        "it" => ["Indice", "Copertina", "Inizio"],
        "ku" => ["Naverok", "Berg", "Destpêk"],
        "nl" => ["Inhoud", "Omslag", "Begin"],
        "pt" => ["Índice", "Capa", "Início"],
        "ru" => ["Содержание", "Обложка", "Начало"],
        _ => ["Contents", "Cover", "Start"],
    }
}

/// Kodun dil kısmı ("tr-TR" → "tr").
fn primary(code: &str) -> String {
    code.split('-').next().unwrap_or("").to_lowercase()
}

/// Küçük harf; `I`, `İ` ve `ı` aynı harftir (Türkçe ve İngilizce büyük harfler birlikte tanınsın).
pub(super) fn fold(t: &str) -> String {
    t.replace(['İ', 'I'], "i").to_lowercase().replace('ı', "i")
}

/// Belgede yazan dil (`declared`) yazıyla çelişmiyorsa odur; çelişiyorsa yazının dili. Emin
/// olunamayan her durumda belgede yazan kalır.
pub(super) fn detect<'t>(declared: &str, text: impl Iterator<Item = &'t str>) -> String {
    // Sözcük → listelerinde geçtiği diller (her dil bir bit).
    let mut known: HashMap<&str, u16> = HashMap::new();
    for (i, (_, list)) in WORDS.iter().enumerate() {
        for w in list.split(' ') {
            *known.entry(w).or_default() |= 1 << i;
        }
    }
    let mut seen: HashMap<u16, usize> = HashMap::new();
    let (mut total, mut yery) = (0, false);
    'text: for part in text {
        let part = fold(part);
        yery |= part.contains('ы');
        for w in part
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.contains(char::is_alphabetic))
        {
            total += 1;
            if let Some(languages) = known.get(w) {
                *seen.entry(*languages).or_default() += 1;
            }
            if total >= SAMPLE {
                break 'text;
            }
        }
    }
    // `a` dilinin sözcüklerinden kaçı geçiyor; `apart`: `b` dilinde olmayanlardan kaçı.
    let hits = |a: usize| -> usize {
        let of = seen.iter().filter(|(l, _)| *l >> a & 1 == 1);
        of.map(|(_, n)| n).sum()
    };
    let apart = |a: usize, b: usize| -> usize {
        let of = seen.iter().filter(|(l, _)| *l >> a & 1 > *l >> b & 1);
        of.map(|(_, n)| n).sum()
    };
    let best = (0..WORDS.len()).max_by_key(|i| hits(*i)).unwrap_or(0);
    // Yazının en az yirmide biri o dilin sözcükleri olmalı. Benzer diller (Türkçe, Azerbaycanca)
    // yalnız ayrıldıkları sözcüklerle karşılaştırılır.
    let sure = total >= ENOUGH
        && hits(best) * 20 >= total
        && (0..WORDS.len()).all(|i| i == best || apart(best, i) > 2 * apart(i, best))
        // Bulgarca, Ukraynaca ve Sırpça da bu sözcüklerin çoğunu kullanır ama "ы" yazmaz.
        && (WORDS[best].0 != "ru" || yery);
    let own = primary(declared);
    if !sure || WORDS[best].0 == own {
        return declared.to_owned();
    }
    // Listede olmayan bir dil yazıyorsa ona karışılmaz: benzer dillerle karışabilir.
    let wrong = match WORDS.iter().position(|(code, _)| *code == own) {
        Some(i) => apart(i, best) * 3 <= apart(best, i),
        None => own == "und",
    };
    if wrong {
        WORDS[best].0.to_owned()
    } else {
        declared.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TURKISH: &str = "Şehrin ışıkları birer birer sönerken Çağla pencereye yaslandı ve bir süre \
        hiç konuşmadı. Bu gece bir şey olacaktı, bunu biliyordu ama ne olduğunu bilmiyordu. \"Gitmeliyiz,\" \
        dedi usulca. Dışarıda yağmur çok hızlıydı; sokak lambaları bile görünmüyordu. Sonra her şey bir anda \
        sessizleşti ve annesi gibi o da pencereden uzaklaştı.";
    const ENGLISH: &str = "It was late and the lights of the city were going out one by one. She leaned \
        on the window and said that they had to leave before the rain stopped. He looked at her for a \
        while, but he did not move. The street was empty and it was hard to see the end of the road with \
        the lamps broken.";
    const GERMAN: &str = "Es war spät und die Lichter der Stadt gingen eins nach dem anderen aus. Sie \
        lehnte sich an das Fenster und sagte, dass sie gehen müssten, bevor der Regen aufhört. Er sah sie \
        eine Weile an, aber er bewegte sich nicht. Die Straße war leer und es war nicht leicht, das Ende \
        zu sehen.";

    /// Hikâyede sık geçen sözcüklerin ("bir", "dedi", "ama") hiçbiri yok.
    const CONTRACT: &str = "Kiracı taşınmazı teslim aldığı durumda korumakla yükümlüdür, sözleşme \
        bitiminde aynı şekilde geri verir. Kira bedeli ayın ilk beş günü içinde kiraya verenin hesabına \
        yatırılır. Taraflar en az üç ay önce yazılı olarak bildirmek koşuluyla sözleşmeyi sona erdirebilir. \
        Depozito, hasar yoksa iki hafta içinde iade edilir. Demirbaş listesi sözleşmenin ekidir, ekler ile \
        sözleşme ayrılmaz bütündür; ancak taraflar ekleri yazılı olarak değiştirebilir. Uyuşmazlıklarda \
        İzmir mahkemeleri yetkilidir.";
    /// Sık sözcüklerinin çoğu Türkçede de var.
    const AZERBAIJANI: &str = "Bir gün bu kəndə bir qoca gəldi. Bir az oturdu, sonra bu evə baxdı və dedi: bu \
        ev mənim idi. Onu heç kim tanımırdı. Sonra bir qadın qapını açdı, onu içəri dəvət etdi və bir stəkan \
        çay verdi. Qoca bir şey demədi, yalnız pəncərədən bu bağa baxdı. Axşam düşəndə o, bir məktub çıxarıb \
        masaya qoydu və sonra səssizcə getdi. Məktubda bir ünvan, bir də bu evin köhnə şəkli var idi.";
    /// Listede yok; sık sözcüklerinin çoğu Rusçada da var.
    const BULGARIAN: &str = "Градът беше тих, а по улиците не се виждаше никой. Тя стоеше до прозореца и \
        гледаше как дъждът вали. Той не каза нищо, но и на нея не ѝ беше до приказки. От кухнята се чуваше \
        радио, а на масата стояха две чаши. Какво ще правим, попита той и погледна към вратата. Не знам, \
        отговори тя, но няма да чакаме до сутринта. Навън вече се чуваха стъпки и гласове на хора.";

    const FINNISH: &str = "Kaupungin valot sammuivat yksi kerrallaan, kun hän nojasi ikkunaan eikä \
        puhunut pitkään aikaan. Sade lakkasi vasta aamulla. Pöydällä oli kirja nimeltä The Lord of the \
        Rings, jonka hän oli saanut lahjaksi isoäidiltään. Kadulla kulki vanha mies, joka kantoi suurta \
        laukkua ja katseli taloja. Kukaan ei tiennyt, mistä mies oli tullut tai minne matka jatkui. Lopulta \
        ovi avautui, ja lämmin valo levisi hiljaiselle pihalle, missä lumi peitti kaikki jäljet.";

    fn run(declared: &str, text: &str) -> String {
        detect(declared, text.lines())
    }

    #[test]
    fn a_template_language_is_corrected() {
        assert_eq!(run("en-US", TURKISH), "tr");
        assert_eq!(run("und", TURKISH), "tr");
        assert_eq!(run("tr-TR", ENGLISH), "en");
        assert_eq!(run("en-US", GERMAN), "de");
        assert_eq!(run("en-US", CONTRACT), "tr");
        assert_eq!(run("tr-TR", AZERBAIJANI), "az");
        // Sayılar sözcük değildir: tarih ve tutar dolu belgede de yazının dili bulunur.
        let figures = format!("{TURKISH} {}", "24.12.2026 1250 ".repeat(200));
        assert_eq!(run("en-US", &figures), "tr");
    }

    #[test]
    fn a_matching_or_unknown_language_stays() {
        // Bölgesiyle birlikte olduğu gibi kalır.
        assert_eq!(run("tr-TR", TURKISH), "tr-TR");
        assert_eq!(run("en-GB", ENGLISH), "en-GB");
        // Listede olmayan dil: yazıya benzeyen başka dil önerilmez.
        assert_eq!(run("uz", TURKISH), "uz");
        assert_eq!(run("en-US", BULGARIAN), "en-US");
        // Birkaç yabancı sözcük (kitap adı) yazının dilini belirlemez.
        assert_eq!(run("und", FINNISH), "und");
        // Kısa yazı ve yazısız belge.
        assert_eq!(run("en-US", "Bir gün ve bir gece."), "en-US");
        assert_eq!(run("und", ""), "und");
        // Türkçe de Azerbaycanca da olabilecek yazı: tahmin edilmez.
        let both = "Bir gün bu evde daha sonra onu gördü. ".repeat(8);
        assert_eq!(run("en-US", &both), "en-US");
        // Yarısı Türkçe yarısı İngilizce: belgede yazan kalır.
        assert_eq!(run("tr-TR", &format!("{TURKISH}\n{ENGLISH}")), "tr-TR");
    }

    /// Listedeki sözcük metindekiyle aynı yazımda olmalı, yoksa hiç eşleşmez.
    #[test]
    fn the_lists_are_written_the_way_text_is_read() {
        assert!(WORDS.len() <= 16);
        for (code, list) in WORDS {
            for w in list.split(' ') {
                assert!(!w.is_empty() && fold(w) == w, "{code}: {w}");
                assert_eq!(
                    list.split(' ').filter(|x| *x == w).count(),
                    1,
                    "{code}: {w}"
                );
            }
        }
    }

    #[test]
    fn capitals_are_read_in_both_alphabets() {
        assert_eq!(fold("İÇİN ILIK Is"), "için ilik is");
        assert_eq!(run("en-US", &TURKISH.to_uppercase()), "tr");
        // Türkçe büyük harfler (`i` → `İ`).
        let upper = TURKISH.replace('i', "İ").to_uppercase();
        assert_eq!(run("en-US", &upper), "tr");
    }
}
