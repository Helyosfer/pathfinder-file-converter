//! Biçimdeki dile (`[$-407]`) göre ay ve gün adları, tarih ayırıcısı, öğleden önce/sonra ve takvimler.

use crate::Locale;

const EN: u32 = 0x09;
const TR: u32 = 0x1F;
const JA: u32 = 0x11;
const ZH: u32 = 0x04;

/// Tam adlar ocaktan ve pazardan başlar; `|` ayırır. Kısa adlar Windows'unkiler: Excel onları yazar.
struct Names {
    lang: u32,
    months: &'static str,
    short: &'static str,
    days: &'static str,
    short_days: &'static str,
    /// Yanında günün sayısı varken ayın adı (Lehçe, Rusça, Çekçe).
    with_day: &'static str,
    date: char,
}

#[rustfmt::skip]
const TABLE: &[Names] = &[
    Names { lang: EN, date: '/', with_day: "",
        months: "January|February|March|April|May|June|July|August|September|October|November|December",
        short: "Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec",
        days: "Sunday|Monday|Tuesday|Wednesday|Thursday|Friday|Saturday",
        short_days: "Sun|Mon|Tue|Wed|Thu|Fri|Sat" },
    Names { lang: TR, date: '.', with_day: "",
        months: "Ocak|Şubat|Mart|Nisan|Mayıs|Haziran|Temmuz|Ağustos|Eylül|Ekim|Kasım|Aralık",
        short: "Oca|Şub|Mar|Nis|May|Haz|Tem|Ağu|Eyl|Eki|Kas|Ara",
        days: "Pazar|Pazartesi|Salı|Çarşamba|Perşembe|Cuma|Cumartesi",
        short_days: "Paz|Pzt|Sal|Çar|Per|Cum|Cmt" },
    Names { lang: 0x07, date: '.', with_day: "",
        months: "Januar|Februar|März|April|Mai|Juni|Juli|August|September|Oktober|November|Dezember",
        short: "Jan|Feb|Mrz|Apr|Mai|Jun|Jul|Aug|Sep|Okt|Nov|Dez",
        days: "Sonntag|Montag|Dienstag|Mittwoch|Donnerstag|Freitag|Samstag",
        short_days: "So|Mo|Di|Mi|Do|Fr|Sa" },
    Names { lang: 0x0C, date: '/', with_day: "",
        months: "janvier|février|mars|avril|mai|juin|juillet|août|septembre|octobre|novembre|décembre",
        short: "janv.|févr.|mars|avr.|mai|juin|juil.|août|sept.|oct.|nov.|déc.",
        days: "dimanche|lundi|mardi|mercredi|jeudi|vendredi|samedi",
        short_days: "dim.|lun.|mar.|mer.|jeu.|ven.|sam." },
    Names { lang: 0x0A, date: '/', with_day: "",
        months: "enero|febrero|marzo|abril|mayo|junio|julio|agosto|septiembre|octubre|noviembre|diciembre",
        short: "ene|feb|mar|abr|may|jun|jul|ago|sep|oct|nov|dic",
        days: "domingo|lunes|martes|miércoles|jueves|viernes|sábado",
        short_days: "dom|lun|mar|mié|jue|vie|sáb" },
    Names { lang: 0x10, date: '/', with_day: "",
        months: "gennaio|febbraio|marzo|aprile|maggio|giugno|luglio|agosto|settembre|ottobre|novembre|dicembre",
        short: "gen|feb|mar|apr|mag|giu|lug|ago|set|ott|nov|dic",
        days: "domenica|lunedì|martedì|mercoledì|giovedì|venerdì|sabato",
        short_days: "dom|lun|mar|mer|gio|ven|sab" },
    Names { lang: 0x16, date: '/', with_day: "",
        months: "janeiro|fevereiro|março|abril|maio|junho|julho|agosto|setembro|outubro|novembro|dezembro",
        short: "jan|fev|mar|abr|mai|jun|jul|ago|set|out|nov|dez",
        days: "domingo|segunda-feira|terça-feira|quarta-feira|quinta-feira|sexta-feira|sábado",
        short_days: "dom|seg|ter|qua|qui|sex|sáb" },
    Names { lang: 0x13, date: '-', with_day: "",
        months: "januari|februari|maart|april|mei|juni|juli|augustus|september|oktober|november|december",
        short: "jan|feb|mrt|apr|mei|jun|jul|aug|sep|okt|nov|dec",
        days: "zondag|maandag|dinsdag|woensdag|donderdag|vrijdag|zaterdag",
        short_days: "zo|ma|di|wo|do|vr|za" },
    Names { lang: 0x1D, date: '-', with_day: "",
        months: "januari|februari|mars|april|maj|juni|juli|augusti|september|oktober|november|december",
        short: "jan|feb|mar|apr|maj|jun|jul|aug|sep|okt|nov|dec",
        days: "söndag|måndag|tisdag|onsdag|torsdag|fredag|lördag",
        short_days: "sön|mån|tis|ons|tor|fre|lör" },
    Names { lang: 0x06, date: '-', with_day: "",
        months: "januar|februar|marts|april|maj|juni|juli|august|september|oktober|november|december",
        short: "jan|feb|mar|apr|maj|jun|jul|aug|sep|okt|nov|dec",
        days: "søndag|mandag|tirsdag|onsdag|torsdag|fredag|lørdag",
        short_days: "sø|ma|ti|on|to|fr|lø" },
    Names { lang: 0x14, date: '.', with_day: "",
        months: "januar|februar|mars|april|mai|juni|juli|august|september|oktober|november|desember",
        short: "jan|feb|mar|apr|mai|jun|jul|aug|sep|okt|nov|des",
        days: "søndag|mandag|tirsdag|onsdag|torsdag|fredag|lørdag",
        short_days: "sø|ma|ti|on|to|fr|lø" },
    Names { lang: 0x15, date: '.',
        months: "styczeń|luty|marzec|kwiecień|maj|czerwiec|lipiec|sierpień|wrzesień|październik|listopad|grudzień",
        with_day: "stycznia|lutego|marca|kwietnia|maja|czerwca|lipca|sierpnia|września|października|listopada|grudnia",
        short: "sty|lut|mar|kwi|maj|cze|lip|sie|wrz|paź|lis|gru",
        days: "niedziela|poniedziałek|wtorek|środa|czwartek|piątek|sobota",
        short_days: "N|Pn|Wt|Śr|Cz|Pt|So" },
    Names { lang: 0x05, date: '.',
        months: "leden|únor|březen|duben|květen|červen|červenec|srpen|září|říjen|listopad|prosinec",
        with_day: "ledna|února|března|dubna|května|června|července|srpna|září|října|listopadu|prosince",
        short: "I|II|III|IV|V|VI|VII|VIII|IX|X|XI|XII",
        days: "neděle|pondělí|úterý|středa|čtvrtek|pátek|sobota",
        short_days: "ne|po|út|st|čt|pá|so" },
    Names { lang: 0x19, date: '.',
        months: "Январь|Февраль|Март|Апрель|Май|Июнь|Июль|Август|Сентябрь|Октябрь|Ноябрь|Декабрь",
        with_day: "января|февраля|марта|апреля|мая|июня|июля|августа|сентября|октября|ноября|декабря",
        short: "янв|фев|мар|апр|май|июн|июл|авг|сен|окт|ноя|дек",
        days: "воскресенье|понедельник|вторник|среда|четверг|пятница|суббота",
        short_days: "Вс|Пн|Вт|Ср|Чт|Пт|Сб" },
];

/// Ay ya da gün adının biçimdeki karşılığı (`mmmm`, `ddd`) ve dili; yalnız İngilizce ve Türkçe.
pub(crate) fn date_word(word: &str) -> Option<(&'static str, Locale)> {
    [(EN, Locale::En), (TR, Locale::Tr)]
        .into_iter()
        .find_map(|(lang, l)| {
            let t = TABLE.iter().find(|t| t.lang == lang)?;
            let lists = [
                (t.months, "mmmm"),
                (t.days, "dddd"),
                (t.short, "mmm"),
                (t.short_days, "ddd"),
            ];
            let hit = |(list, _): &(&str, _)| list.split('|').any(|n| n == word);
            lists.into_iter().find(hit).map(|(_, code)| (code, l))
        })
}

/// Biçimdeki dil kodu: `409`, `10409`, `FC19`, `en-US`. Başlardaki basamaklar rakamların yazısını ve
/// takvimi söyler; `-1`, `-2` gibi küçük sayılar dil değil para simgesinin yeridir.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Lang {
    lang: Option<u32>,
    region: u32,
    pub calendar: u32,
}

impl Lang {
    pub fn read(code: &str) -> Self {
        let code = code.split(',').next().unwrap_or("").to_lowercase();
        if let Ok(n) = u32::from_str_radix(&code, 16) {
            let region = n & 0xFFFF;
            return Lang {
                lang: (region >= 0x400).then_some(region & 0x3FF),
                region,
                calendar: n >> 16 & 0xFF,
            };
        }
        let known = [
            ("en", EN),
            ("tr", TR),
            ("de", 0x07),
            ("fr", 0x0C),
            ("es", 0x0A),
            ("it", 0x10),
            ("pt", 0x16),
            ("nl", 0x13),
            ("sv", 0x1D),
            ("da", 0x06),
            ("nb", 0x14),
            ("nn", 0x14),
            ("pl", 0x15),
            ("cs", 0x05),
            ("ru", 0x19),
            ("ja", JA),
            ("zh", ZH),
        ];
        let name = code.split('-').next().unwrap_or("");
        Lang {
            lang: known.iter().find(|k| k.0 == name).map(|k| k.1),
            region: if code == "zh-tw" { 0x404 } else { 0 },
            calendar: 0,
        }
    }

    fn names(self, l: Locale) -> &'static Names {
        let own = if l == Locale::Tr { TR } else { EN };
        let find = |k: u32| TABLE.iter().find(|n| n.lang == k);
        self.lang
            .and_then(find)
            .or_else(|| find(own))
            .unwrap_or(&TABLE[0])
    }

    pub fn month(self, l: Locale, month: usize, n: usize, day: bool) -> String {
        let t = self.names(l);
        let list = match n {
            3 => t.short,
            _ if day && !t.with_day.is_empty() => t.with_day,
            _ => t.months,
        };
        let name = list.split('|').nth(month.saturating_sub(1)).unwrap_or("");
        match n {
            5 => name.chars().take(1).collect::<String>().to_uppercase(),
            _ => name.to_owned(),
        }
    }

    pub fn day(self, l: Locale, week: usize, n: usize) -> &'static str {
        let t = self.names(l);
        let list = if n == 3 { t.short_days } else { t.days };
        list.split('|').nth(week).unwrap_or("")
    }

    pub fn date_mark(self, l: Locale) -> char {
        self.names(l).date
    }

    /// Öğleden önce/sonra. `A/P` dil söylenmemişse yazıldığı gibi kalır.
    pub fn half(self, l: Locale, written: &str, pm: bool) -> String {
        if written.len() == 3 && self.lang.is_none() {
            return written
                .split('/')
                .nth(usize::from(pm))
                .unwrap_or("")
                .to_owned();
        }
        let own = (l == Locale::Tr && self.lang.is_none()).then_some(TR);
        let (am, after) = match self.lang.or(own) {
            Some(TR) => ("ÖÖ", "ÖS"),
            Some(0x05) => ("dop.", "odp."),
            Some(JA) => ("午前", "午後"),
            Some(ZH) => ("上午", "下午"),
            _ => ("AM", "PM"),
        };
        if pm { after } else { am }.to_owned()
    }

    /// `yyyy`: Tay takviminde 543 ileridedir.
    pub fn year(self, y: i64) -> i64 {
        if self.calendar == 7 {
            y + 543
        } else {
            y
        }
    }

    /// `e`: Japonya'da dönemin, Tayvan'da cumhuriyetin yılı; başka dilde takvim yılı.
    pub fn era_year(self, y: i64, m: usize, d: u32) -> i64 {
        match (self.lang, self.region) {
            (Some(JA), _) => y - era(y, m, d).0 + 1,
            (_, 0x404) => y - 1911,
            _ => self.year(y),
        }
    }

    /// `g`, `gg`, `ggg`: Japon döneminin adı.
    pub fn era_name(self, y: i64, m: usize, d: u32, n: usize) -> &'static str {
        if self.lang != Some(JA) {
            return "";
        }
        let names = era(y, m, d).1;
        names[n.clamp(1, 3) - 1]
    }
}

/// Dönemin başladığı yıl ve adları.
fn era(y: i64, m: usize, d: u32) -> (i64, [&'static str; 3]) {
    let day = (y, m, d);
    if day >= (2019, 5, 1) {
        (2019, ["R", "令", "令和"])
    } else if day >= (1989, 1, 8) {
        (1989, ["H", "平", "平成"])
    } else if day >= (1926, 12, 25) {
        (1926, ["S", "昭", "昭和"])
    } else if day >= (1912, 7, 30) {
        (1912, ["T", "大", "大正"])
    } else {
        (1868, ["M", "明", "明治"])
    }
}
