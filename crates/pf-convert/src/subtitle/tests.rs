use super::*;
use Format::{Ass, Srt, Txt, Vtt};

/// Çevrilen metin (BOM'suz, satır sonları `\n`) ve notlar.
fn turn(text: &str, from: Format, to: Format) -> (String, Vec<&'static str>) {
    let (out, notes) = translate(text, from, to).unwrap();
    (out.replace("\r\n", "\n"), notes)
}

fn plain(text: &str, from: Format, to: Format) -> String {
    let (out, notes) = turn(text, from, to);
    assert!(notes.is_empty(), "{notes:?}");
    out
}

/// ASS'nin yalnız konuşma satırları.
fn events(text: &str, from: Format) -> Vec<String> {
    let (out, _) = turn(text, from, Ass);
    let lines = out.lines().filter_map(|l| l.strip_prefix("Dialogue: 0,"));
    lines.map(str::to_owned).collect()
}

fn ass(events: &str) -> String {
    format!(
        "[Script Info]\nScriptType: v4.00+\nPlayResX: 640\n\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\nStyle: Default,Arial,20,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,2,2,2,10,10,10,1\nStyle: Eğik,Arial,20,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,-1,0,0,100,100,0,0,1,2,2,2,10,10,10,1\nStyle: Üst,Arial,20,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,-1,0,0,0,100,100,0,0,1,2,2,8,10,10,10,1\n\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n{events}"
    )
}

const TWO: &str = "1\n00:00:01,000 --> 00:00:02,500\nMerhaba dünya\n\n2\n01:00:03,040 --> 01:00:04,000\n- Nasılsın?\n- İyiyim, ğüşıöç.\n\n";

#[test]
fn srt_and_vtt_go_back_and_forth() {
    let vtt = plain(TWO, Srt, Vtt);
    assert_eq!(
        vtt,
        "WEBVTT\n\n00:00:01.000 --> 00:00:02.500\nMerhaba dünya\n\n01:00:03.040 --> 01:00:04.000\n- Nasılsın?\n- İyiyim, ğüşıöç.\n\n"
    );
    assert_eq!(plain(&vtt, Vtt, Srt), TWO);
}

#[test]
fn srt_and_ass_go_back_and_forth() {
    let ass = plain(TWO, Srt, Ass);
    assert!(ass.starts_with("[Script Info]\n"));
    let lines: Vec<_> = ass.lines().filter(|l| l.starts_with("Dialogue:")).collect();
    assert_eq!(
        lines,
        [
            "Dialogue: 0,0:00:01.00,0:00:02.50,Default,,0,0,0,,Merhaba dünya",
            "Dialogue: 0,1:00:03.04,1:00:04.00,Default,,0,0,0,,- Nasılsın?\\N- İyiyim, ğüşıöç.",
        ]
    );
    assert_eq!(plain(&ass, Ass, Srt), TWO);
}

#[test]
fn text_has_one_line_for_every_subtitle() {
    let srt = "1\n00:00:01,000 --> 00:00:02,000\n<i>Uzun bir\ncümle</i>\n\n2\n00:00:02,000 --> 00:00:03,000\n- Sen mi?\n- Ben.\n\n3\n00:00:03,000 --> 00:00:04,000\nyine\n\n4\n00:00:04,000 --> 00:00:05,000\nyine\n\n";
    assert_eq!(
        plain(srt, Srt, Txt),
        "Uzun bir cümle\n- Sen mi?\n- Ben.\nyine\nyine\n"
    );
}

#[test]
fn styles_of_the_text_stay_where_they_can() {
    let srt = "1\n00:00:01,000 --> 00:00:02,000\n{\\an8}<b>Kalın</b> <i>eğik\niki satır</i> <u>altı</u> <font color=\"#ff0000\">kırmızı</font>\n\n";
    assert_eq!(
        events(srt, Srt),
        ["0:00:01.00,0:00:02.00,Default,,0,0,0,,{\\an8}{\\b1}Kalın{\\b0} {\\i1}eğik\\Niki satır{\\i0} {\\u1}altı{\\u0} {\\c&H0000FF&}kırmızı{\\c}"]
    );
    let ass = turn(srt, Srt, Ass).0;
    assert_eq!(plain(&ass, Ass, Srt), srt);
    let (vtt, notes) = turn(srt, Srt, Vtt);
    assert_eq!(notes, [""; 0]);
    assert!(vtt.contains("--> 00:00:02.000 line:0\n<b>Kalın</b> <i>eğik\niki satır</i> <u>altı</u> <c.red>kırmızı</c>\n"), "{vtt}");
    assert_eq!(plain(&vtt, Vtt, Srt), srt);
    // WebVTT'nin hazır renklerinden olmayan renk ve üstü çizili yazı oraya giremez.
    for text in ["<font color=\"#123456\">a</font>", "<s>a</s>"] {
        let srt = format!("1\n00:00:01,000 --> 00:00:02,000\n{text}\n\n");
        let (vtt, notes) = turn(&srt, Srt, Vtt);
        assert!(
            vtt.ends_with("\na\n\n") && notes == ["styling"],
            "{vtt} {notes:?}"
        );
        assert_eq!(plain(&srt, Srt, Txt), "a\n");
        assert_eq!(plain(&turn(&srt, Srt, Ass).0, Ass, Srt), srt);
    }
}

/// Karşılıkları olmayan ya da özel anlamlı işaretler yazıyı bozmaz.
#[test]
fn special_characters_survive() {
    let srt =
        "1\n00:00:01,000 --> 00:00:02,000\n5 < 7 & 7 > 5 {gülüşmeler} C:\\Notlar <3 <müzik>\n\n";
    let vtt = plain(srt, Srt, Vtt);
    assert!(
        vtt.contains("5 &lt; 7 &amp; 7 &gt; 5 {gülüşmeler} C:\\Notlar &lt;3 &lt;müzik&gt;\n"),
        "{vtt}"
    );
    assert_eq!(plain(&vtt, Vtt, Srt), srt);
    let line = &events(srt, Srt)[0];
    // `\N` ASS'de satır sonudur; araya giren görünmez birleştirici onu düz yazı yapar.
    assert!(
        line.ends_with("5 < 7 & 7 > 5 \\{gülüşmeler\\} C:\\\u{2060}Notlar <3 <müzik>"),
        "{line}"
    );
    assert_eq!(plain(&turn(srt, Srt, Ass).0, Ass, Srt), srt);
    // Sondaki ters bölü kapanış etiketini yazıya çevirmez.
    let last = "1\n00:00:01,000 --> 00:00:02,000\n<i>C:\\</i>\nyeni\n\n";
    let line = &events(last, Srt)[0];
    assert!(line.ends_with("{\\i1}C:\\\u{2060}{\\i0}\\Nyeni"), "{line}");
    assert_eq!(plain(&turn(last, Srt, Ass).0, Ass, Srt), last);
    let html = "1\n00:00:01,000 --> 00:00:02,000\nTom &amp; Jerry&nbsp;&lt;3\n\n";
    assert_eq!(plain(html, Srt, Txt), "Tom & Jerry <3\n");
}

/// Gerçek dosyalardaki düzensizlikler.
#[test]
fn untidy_srt_files_are_read() {
    let texts = |srt: &str| plain(srt, Srt, Txt);
    // Sırasız, boş satırsız, noktalı, saatsiz, koordinatlı; boş satırı olan yazı; boş altyazı.
    assert_eq!(
        texts("00:00:01,000 --> 00:00:02,000\na\n00:00:03,000 --> 00:00:04,000\nb"),
        "a\nb\n"
    );
    assert_eq!(
        texts("1\n00:00:01.000 --> 00:00:02.000\na\n2\n00:03,000 --> 00:04,000\nb\n"),
        "a\nb\n"
    );
    assert_eq!(
        texts("1\n00:00:01,000 --> 00:00:02,000 X1:1 X2:2 Y1:3 Y2:4\na\n"),
        "a\n"
    );
    assert_eq!(texts("1\n00:00:01,000 --> 00:00:02,000\nbir\n\niki\n\n2\n00:00:03,000 --> 00:00:04,000\n\n\n3\n00:00:05,000 --> 00:00:06,000\n42\n"), "bir iki\n42\n");
    // Numarası boş satırla ayrılmış; sıradaki numara olmayan sayı yazıdandır.
    assert_eq!(texts("1\n00:00:01,000 --> 00:00:02,000\na\n2\n\n00:00:03,000 --> 00:00:04,000\nkaç?\n42\n\n00:00:05,000 --> 00:00:06,000\nc\n"), "a\nkaç? 42\nc\n");
    // Eski Mac ve bozuk satır sonları.
    for end in ["\r", "\r\r\n", "\n\r"] {
        assert_eq!(
            texts(&TWO.replace('\n', end)),
            "Merhaba dünya\n- Nasılsın?\n- İyiyim, ğüşıöç.\n",
            "{end:?}"
        );
    }
    // Yazısı zaman satırında olan.
    assert_eq!(texts("1\n00:00:01,000 --> 00:00:02,000 a\nb\n"), "a b\n");
    // Zamanı geri giden altyazı yerine konur, numaralar yenilenir.
    let mixed = "7\n00:00:05,000 --> 00:00:06,000\nb\n\n9\n00:00:01,000 --> 00:00:02,000\na\n\n";
    assert_eq!(
        plain(mixed, Srt, Srt),
        "1\n00:00:01,000 --> 00:00:02,000\na\n\n2\n00:00:05,000 --> 00:00:06,000\nb\n\n"
    );
}

#[test]
fn web_page_tags_are_not_text() {
    let line =
        "<span style=\"color:x\">a</span> <em>b</em> <big>c</big> <strong>d</strong> <3 <gülüyor>";
    let srt = format!("1\n00:00:01,000 --> 00:00:02,000\n{line}\n\n");
    assert_eq!(plain(&srt, Srt, Txt), "a b c d <3 <gülüyor>\n");
    assert!(plain(&srt, Srt, Srt).contains("a <i>b</i> c <b>d</b> <3 <gülüyor>"));
}

/// Yazım hatası olan zaman satırı ekranda yazı olarak görünmez, altyazısı da öncekine karışmaz.
#[test]
fn a_damaged_time_line_does_not_become_text() {
    let srt = "1\n00:00:01,000 --> 00:00:02,000\nbir\n\n2\n00v00:02,500 --> 00:00:04,000\niki\n\n3\n00:00:05,000 --&gt; 00:00:06,000\nüç\n\n4\n00:00:07,000 --> 8,000\ndört\n\n5\n00:00:09,000 --> 00:00:10,000\nbeş\n\n";
    assert_eq!(
        plain(srt, Srt, Vtt),
        "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nbir\n\n00:00:02.000 --> 00:00:04.000\niki\n\n00:00:05.000 --> 00:00:06.000\nüç\n\n00:00:07.000 --> 00:00:09.000\ndört\n\n00:00:09.000 --> 00:00:10.000\nbeş\n\n"
    );
}

/// Zamanı okunamayan WebVTT altyazısı dışarıda kalır ama söylenir.
#[test]
fn a_vtt_subtitle_with_an_unreadable_time_is_reported() {
    let vtt = "WEBVTT\n\n00:01.000 --> 00:02.000\nbir\n\n00v03.000 --> 00:04.000\niki\n\n";
    let (out, notes) = turn(vtt, Vtt, Txt);
    assert_eq!((out.as_str(), notes), ("bir\n", vec!["untimedText"]));
}

/// ASS'nin zamanı saniyenin yüzde biridir; daha kısa duran altyazı yuvarlanınca süresiz kalıp kaybolmaz.
#[test]
fn a_very_short_subtitle_is_not_lost_in_ass() {
    let srt = "1\n00:00:01,000 --> 00:00:01,002\nbir\n\n2\n00:00:01,002 --> 00:00:02,000\niki\n\n";
    assert_eq!(
        events(srt, Srt),
        [
            "0:00:01.00,0:00:01.01,Default,,0,0,0,,bir",
            "0:00:01.00,0:00:02.00,Default,,0,0,0,,iki"
        ]
    );
}

/// Düz metinde de peş peşe söylenen söz iki kez yazılır; yalnız üst üste duran katmanlar birdir.
#[test]
fn words_said_twice_are_written_twice_in_a_text() {
    let srt = "1\n00:00:01,000 --> 00:00:02,000\nTeşekkürler.\n\n2\n00:00:02,000 --> 00:00:03,000\nTeşekkürler.\n\n";
    assert_eq!(plain(srt, Srt, Txt), "Teşekkürler.\nTeşekkürler.\n");
    let layers = ass("Dialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,{\\c&H0000FF&}Tabela\nDialogue: 1,0:00:01.00,0:00:02.00,Üst,,0,0,0,,Işık\nDialogue: 2,0:00:01.00,0:00:02.00,Default,,0,0,0,,Tabela\n");
    assert_eq!(turn(&layers, Ass, Txt).0, "Tabela\nIşık\n");
}

/// Bitişi yazılmamış ya da başlangıcıyla aynı olan altyazı hiç görünmezdi; sonraki başlayana dek durur.
#[test]
fn subtitles_without_a_length_are_shown() {
    let srt = "1\n00:00:01,000 --> 00:00:01,000\na\n\n2\n00:00:03,000 --> 00:00:02,000\nb\n\n3\n00:01:00,000 --> 00:01:01,000\nc\n\n";
    assert_eq!(
        plain(srt, Srt, Srt),
        "1\n00:00:01,000 --> 00:00:03,000\na\n\n2\n00:00:03,000 --> 00:00:08,000\nb\n\n3\n00:01:00,000 --> 00:01:01,000\nc\n\n"
    );
}

/// İki kez söylenen söz iki altyazıdır; ASS'den geçince de.
#[test]
fn words_said_twice_stay_two_subtitles() {
    let srt =
        "1\n00:00:01,000 --> 00:00:02,000\nHayır!\n\n2\n00:00:02,000 --> 00:00:03,000\nHayır!\n\n";
    assert_eq!(plain(&plain(srt, Srt, Ass), Ass, Srt), srt);
}

#[test]
fn vtt_extras_are_left_out() {
    let vtt = "WEBVTT - Başlık\nKind: captions\nLanguage: tr\n\nNOTE yorum\niki satır\n\ngiriş\n00:01.000 --> 00:02.000 align:start position:0%\n<v Ali>Selam</v> <c.sarı.yellow>sarı</c> <lang en>hi</lang> <00:01.500>son&lrm;\n\n1\n00:03.000 --> 00:04.000 line:5%\nüstte\n\n00:05.000 --> 00:06.000 line:50%\nortada\n";
    let srt = plain(vtt, Vtt, Srt);
    assert_eq!(
        srt,
        "1\n00:00:01,000 --> 00:00:02,000\nAli: Selam <font color=\"#ffff00\">sarı</font> hi son\u{200e}\n\n2\n00:00:03,000 --> 00:00:04,000\n{\\an8}üstte\n\n3\n00:00:05,000 --> 00:00:06,000\n{\\an5}ortada\n\n"
    );
    // Sayfanın kendi biçemleri taşınmaz.
    let styled = "WEBVTT\n\nSTYLE\n::cue { color: red }\n\n00:01.000 --> 00:02.000\na\n";
    assert_eq!(turn(styled, Vtt, Srt).1, ["styling"]);
    assert_eq!(turn(styled, Vtt, Txt).1, [""; 0]);
}

/// YouTube'un kendiliğinden yazdığı altyazı: her satır iki kez, araları 10 ms.
#[test]
fn rolling_captions_are_said_once() {
    let vtt = "WEBVTT\nKind: captions\nLanguage: tr\n\n00:00:00.160 --> 00:00:02.389 align:start position:0%\n \nherkese<00:00:00.480><c> merhaba</c>\n\n00:00:02.389 --> 00:00:02.399 align:start position:0%\nherkese merhaba\n \n\n00:00:02.399 --> 00:00:04.150 align:start position:0%\nherkese merhaba\nkanalıma<00:00:02.560><c> hoş</c><00:00:02.720><c> geldiniz</c>\n\n00:00:04.150 --> 00:00:04.160 align:start position:0%\nkanalıma hoş geldiniz\n \n";
    assert_eq!(
        plain(vtt, Vtt, Txt),
        "herkese merhaba\nkanalıma hoş geldiniz\n"
    );
    assert_eq!(
        plain(vtt, Vtt, Srt),
        "1\n00:00:00,160 --> 00:00:02,399\nherkese merhaba\n\n2\n00:00:02,399 --> 00:00:04,160\nkanalıma hoş geldiniz\n\n"
    );
}

#[test]
fn ass_styles_become_simple_tags() {
    let text = ass("Dialogue: 0,0:00:01.00,0:00:02.00,Eğik,,0,0,0,,Stil eğik, {\\i0}değil{\\r}, yine\nDialogue: 0,0:00:03.00,0:00:04.00,Üst,,0,0,0,,{\\b0}üstte\\hve\\nbir satır\nComment: 0,0:00:03.00,0:00:04.00,Default,,0,0,0,,yorum\nDialogue: 0,0:00:05.00,0:00:06.00,Default,,0,0,0,,{\\k20}ka{\\kf30}ra{yorum}{\\an2}oke\nDialogue: 0,0:00:07.00,0:00:08.00,Default,,0,0,0,,{\\p1}m 0 0 l 10 10{\\p0}\n");
    let (srt, notes) = turn(&text, Ass, Srt);
    assert_eq!(
        srt,
        "1\n00:00:01,000 --> 00:00:02,000\n<i>Stil eğik, </i>değil<i>, yine</i>\n\n2\n00:00:03,000 --> 00:00:04,000\n{\\an8}üstte ve bir satır\n\n3\n00:00:05,000 --> 00:00:06,000\nkaraoke\n\n"
    );
    // `\\n` yalnız satırları kendi bölen belgede (WrapStyle 2) satır sonudur. Karaoke ve çizim söylenir.
    assert_eq!(notes, ["styling"]);
    let own = text.replace("PlayResX: 640", "WrapStyle: 2");
    assert!(turn(&own, Ass, Srt).0.contains("üstte ve\nbir satır\n"));
    let simple = ass("Dialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,{\\i1}a{\\i0}\n");
    assert_eq!(turn(&simple, Ass, Srt).1, [""; 0]);
    let placed =
        ass("Dialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,{\\pos(10,20)\\fnArial}a\n");
    assert_eq!(
        turn(&placed, Ass, Srt),
        (
            "1\n00:00:01,000 --> 00:00:02,000\na\n\n".into(),
            vec!["styling"]
        )
    );
    assert_eq!(turn(&placed, Ass, Txt).1, [""; 0]);
}

/// Kare kare hareket eden yazı (tabela) tek altyazıdır; ışıltısı için iki kez yazılan da.
#[test]
fn repeated_ass_lines_are_joined() {
    let text = ass("Dialogue: 0,0:00:01.00,0:00:01.04,Üst,,0,0,0,,{\\pos(1,1)}TOKYO\nDialogue: 0,0:00:01.04,0:00:01.08,Üst,,0,0,0,,{\\pos(2,1)}TOKYO\nDialogue: 1,0:00:01.00,0:00:03.00,Default,,0,0,0,,konuşma\nDialogue: 2,0:00:01.00,0:00:03.00,Default,,0,0,0,,{\\blur3}konuşma\nDialogue: 0,0:00:01.08,0:00:02.00,Üst,,0,0,0,,{\\pos(3,1)}TOKYO\nDialogue: 0,0:00:09.00,0:00:10.00,Üst,,0,0,0,,TOKYO\n");
    assert_eq!(
        turn(&text, Ass, Srt).0,
        "1\n00:00:01,000 --> 00:00:02,000\n{\\an8}<b>TOKYO</b>\n\n2\n00:00:01,000 --> 00:00:03,000\nkonuşma\n\n3\n00:00:09,000 --> 00:00:10,000\n{\\an8}<b>TOKYO</b>\n\n"
    );
}

/// Eski SSA: başka sütunlar, yer numaraları başka (6 üst orta, 10 orta).
#[test]
fn old_ssa_is_read() {
    let ssa = "[Script Info]\nScriptType: v4.00\n\n[V4 Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, TertiaryColour, BackColour, Bold, Italic, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, AlphaLevel, Encoding\nStyle: Song,Verdana,15,7363111,8454016,0,16777215,0,-1,1,1,0,6,30,30,16,0,0\nStyle: Mid,Verdana,15,7363111,8454016,0,16777215,0,0,1,1,0,10,30,30,16,0,0\n\n[Events]\nFormat: Marked, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: Marked=0,0:00:01.00,0:00:02.00,Song,,0000,0000,0000,,şarkı, virgüllü\nDialogue: Marked=0,0:00:03.00,0:00:04.00,Mid,,0000,0000,0000,,{\\a2}altta\n";
    assert_eq!(
        turn(ssa, Ass, Srt).0,
        "1\n00:00:01,000 --> 00:00:02,000\n{\\an8}<i>şarkı, virgüllü</i>\n\n2\n00:00:03,000 --> 00:00:04,000\naltta\n\n"
    );
}

#[test]
fn a_text_with_times_becomes_subtitles() {
    let youtube = "0:00\nherkese merhaba\n0:03\nkanalıma\nhoş geldiniz\n1:02:03\nson\n";
    assert_eq!(
        plain(youtube, Txt, Srt),
        "1\n00:00:00,000 --> 00:00:03,000\nherkese merhaba\n\n2\n00:00:03,000 --> 00:00:08,000\nkanalıma\nhoş geldiniz\n\n3\n01:02:03,000 --> 01:02:08,000\nson\n\n"
    );
    // Aynı anda başlayan satırlar bir aradadır. Yazı sonraki başlayana dek durur, en çok beş saniye.
    let lyrics = "[00:01.00]bir\n[00:01.00]iki\n[00:01.50]üç\n";
    assert_eq!(
        plain(lyrics, Txt, Vtt),
        "WEBVTT\n\n00:00:01.000 --> 00:00:01.500\nbir\niki\n\n00:00:01.500 --> 00:00:06.500\nüç\n\n"
    );
    // Başlıkta kalan, süresi olmayan yazı söylenir.
    let titled = "Toplantı\n\n[0:01] a\n[0:05] b\n";
    assert_eq!(turn(titled, Txt, Srt).1, ["untimedText"]);
}

/// Saatle başlayan bir cümle zaman değildir; öbürlerinin sırasına uymaz.
#[test]
fn a_sentence_may_start_with_a_clock() {
    let text = "0:01\nkaçta gelirsin\n0:03\n12:30 iyi mi\n0:05\nolur\n0:08\ntamam\n0:09\ngörüşürüz\n0:12\nhoşça kal\n";
    let srt = plain(text, Txt, Srt);
    assert!(
        srt.contains("2\n00:00:03,000 --> 00:00:05,000\n12:30 iyi mi\n\n3\n"),
        "{srt}"
    );
    assert_eq!(srt.matches("-->").count(), 6);
}

/// Saatten sonraki çizgi her satırda varsa ayırıcıdır, birkaçındaysa konuşmanındır.
#[test]
fn a_dash_after_the_time_is_a_separator_only_if_every_line_has_it() {
    let every = "0:01 - Merhaba\n0:03 - Nasılsın\n0:05 - İyiyim\n";
    assert_eq!(plain(every, Txt, Txt), "Merhaba\nNasılsın\nİyiyim\n");
    let some = "0:01 Kapı çalar\n0:03 - Kim o?\n0:05 Ses yok\n";
    assert_eq!(plain(some, Txt, Txt), "Kapı çalar\n- Kim o?\nSes yok\n");
}

#[test]
fn a_text_without_times_is_refused() {
    for text in ["merhaba", "saat 0:05 oldu\nsonra gitti", ""] {
        assert_eq!(
            translate(text, Txt, Srt),
            Err(ConvertError::NoTimes),
            "{text}"
        );
    }
    for (text, from) in [("WEBVTT\n", Vtt), ("[Script Info]\n", Ass), ("", Srt)] {
        assert_eq!(
            translate(text, from, Txt),
            Err(ConvertError::NoSubtitles),
            "{from:?}"
        );
    }
}

/// Dosyanın kendisi: kodlama, işaret (BOM), satır sonları.
#[test]
fn files_are_written_in_utf8() {
    let d = tempfile::tempdir().unwrap();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let ctl = Control::new(&cancel, &|_| {});
    let old = encoding_rs::WINDOWS_1254.encode(TWO).0.into_owned();
    let src = d.path().join("eski.srt");
    std::fs::write(&src, &old).unwrap();
    let run = |to| {
        let out = crate::convert(&src, to, &crate::Options::default(), &ctl).unwrap();
        (out.files[0].clone(), std::fs::read(&out.files[0]).unwrap())
    };
    // Aynı biçim: yalnız kodlama düzelir, dosyanın içi olduğu gibi kalır.
    let (path, bytes) = run(Srt);
    assert_eq!(path, d.path().join("eski (1).srt"));
    assert_eq!(bytes, [b"\xEF\xBB\xBF", TWO.as_bytes()].concat());
    let (path, bytes) = run(Vtt);
    assert_eq!(path, d.path().join("eski.vtt"));
    assert!(bytes.starts_with(b"WEBVTT\n") && String::from_utf8(bytes).unwrap().contains("ğüşıöç"));
    let (_, bytes) = run(Ass);
    assert!(bytes.starts_with(b"\xEF\xBB\xBF[Script Info]\r\n"));
    let (_, bytes) = run(Txt);
    assert!(bytes.starts_with(b"\xEF\xBB\xBFMerhaba"));
    assert_eq!(std::fs::read(&src).unwrap(), old, "kaynak değişmemeli");
}

#[test]
fn vtt_settings_in_an_srt_are_not_text() {
    let srt = "1\n00:00:01,000 --> 00:00:02,000 align:start position:0%\na\n\n2\n00:00:03,000 --> 00:00:04,000  line:15% align:center\nb\n\n";
    assert_eq!(
        plain(srt, Srt, Srt),
        "1\n00:00:01,000 --> 00:00:02,000\na\n\n2\n00:00:03,000 --> 00:00:04,000\n{\\an8}b\n\n"
    );
}

/// Betiklerin yuvarladığı (`0:00:60.00`), sıfırı eksik ya da iki noktalı zamanlar da zamandır.
#[test]
fn untidy_ass_times_are_read() {
    let text = ass("Dialogue: 0,0:00:01.50,0:00:60.00,Default,,0,0,0,,a\nDialogue: 0,0:01:9.50,0:01:10.00,Default,,0,0,0,,b\nDialogue: 0,0:01:11:50,0:01:12:00,Default,,0,0,0,,c\n");
    assert_eq!(
        plain(&text, Ass, Srt),
        "1\n00:00:01,500 --> 00:01:00,000\na\n\n2\n00:01:09,500 --> 00:01:10,000\nb\n\n3\n00:01:11,500 --> 00:01:12,000\nc\n\n"
    );
    let odd = ass("Dialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,a\nDialogue: 0,yok,0:00:02.00,Default,,0,0,0,,b\n");
    assert_eq!(turn(&odd, Ass, Srt).1, ["untimedText"]);
}

/// Yinelenen satır ancak hemen ardından gelirse kayan altyazıdır.
#[test]
fn repeated_words_in_timed_captions_stay() {
    let vtt = "WEBVTT\n\n00:02.000 --> 00:09.000\n[Müzik]\n\n00:09.000 --> 00:10.000\nbir<00:09.500><c> iki</c>\n\n01:10.000 --> 01:15.000\n[Müzik]\n\n01:20.000 --> 01:22.000\nYağmur<01:21.000> yağıyor\nseller akıyor\n\n01:22.000 --> 01:24.000\nArap kızı\nseller akıyor\n";
    assert_eq!(
        plain(vtt, Vtt, Srt),
        "1\n00:00:02,000 --> 00:00:09,000\n[Müzik]\n\n2\n00:00:09,000 --> 00:00:10,000\nbir iki\n\n3\n00:01:10,000 --> 00:01:15,000\n[Müzik]\n\n4\n00:01:20,000 --> 00:01:22,000\nYağmur yağıyor\nseller akıyor\n\n5\n00:01:22,000 --> 00:01:24,000\nArap kızı\nseller akıyor\n\n"
    );
}

#[test]
fn a_line_of_lyrics_may_have_several_times() {
    let lrc = "[00:21.10][00:45.10]Nakarat\n[00:25.00]kıta\n";
    assert_eq!(
        plain(lrc, Txt, Srt),
        "1\n00:00:21,100 --> 00:00:25,000\nNakarat\n\n2\n00:00:25,000 --> 00:00:30,000\nkıta\n\n3\n00:00:45,100 --> 00:00:50,100\nNakarat\n\n"
    );
    let ranged = "0:01 - 0:05 Merhaba\n[0:06 - 0:07] dünya\n";
    assert_eq!(
        plain(ranged, Txt, Srt),
        "1\n00:00:01,000 --> 00:00:05,000\nMerhaba\n\n2\n00:00:06,000 --> 00:00:07,000\ndünya\n\n"
    );
}

#[test]
fn text_is_not_mistaken_for_a_number() {
    let bare = "00:00:01,000 --> 00:00:02,000\n1\n\n00:00:03,000 --> 00:00:04,000\n2\n\n00:00:05,000 --> 00:00:06,000\n3\n";
    assert_eq!(plain(bare, Srt, Txt), "1\n2\n3\n");
    // Birleştirilmiş iki dosya: ikincinin başındaki işaret yazı değildir.
    let joined = "1\n00:00:01,000 --> 00:00:02,000\na\n\n\u{feff}1\n00:00:03,000 --> 00:00:04,000\nb\n\u{1a}";
    assert_eq!(plain(joined, Srt, Txt), "a\nb\n");
    let huge =
        "4294967295\n00:00:01,000 --> 00:00:02,000\na\n7\n\n00:00:03,000 --> 00:00:04,000\nb\n";
    assert_eq!(plain(huge, Srt, Txt), "a 7\nb\n");
    // Zamanı olmayan yazı söylenir.
    let credit = "Çeviri: Ahmet\n\n1\n00:00:01,000 --> 00:00:02,000\na\n";
    assert_eq!(turn(credit, Srt, Vtt).1, ["untimedText"]);
    let early = "1\n-00:00:01,500 --> 00:00:02,000\na\n";
    assert!(plain(early, Srt, Srt).contains("00:00:00,000 --> 00:00:02,000\na\n"));
}

/// Toplantı dökümlerinde konuşan yalnız etikettedir; değiştikçe yazılır.
#[test]
fn speakers_are_named_when_they_change() {
    let vtt = "WEBVTT\n\n00:01.000 --> 00:02.000\n<v Ayşe Kaya>Bütçe onaylandı.</v>\n\n00:02.000 --> 00:03.000\n<v Ayşe Kaya>Sıradaki konu.</v>\n\n00:03.000 --> 00:04.000\n<v.loud Ali>Hazırım.\n<v Ayşe Kaya>Güzel.\n";
    assert_eq!(
        plain(vtt, Vtt, Txt),
        "Ayşe Kaya: Bütçe onaylandı.\nSıradaki konu.\nAli: Hazırım. Ayşe Kaya: Güzel.\n"
    );
}

#[test]
fn colours_by_name_are_kept_and_other_font_settings_named() {
    let srt = |tag: &str| format!("1\n00:00:01,000 --> 00:00:02,000\n<font {tag}>a</font>\n\n");
    for (tag, hex) in [
        ("color=\"green\"", "008000"),
        ("color='#fff'", "ffffff"),
        ("color=Orange", "ffa500"),
        ("color=#FF0000", "ff0000"),
    ] {
        let out = plain(&srt(tag), Srt, Srt);
        assert!(
            out.contains(&format!("<font color=\"#{hex}\">a</font>")),
            "{tag}: {out}"
        );
    }
    for tag in ["face=\"Arial\"", "size=20", "color=\"yok\""] {
        assert_eq!(turn(&srt(tag), Srt, Vtt).1, ["styling"], "{tag}");
    }
}

#[test]
fn a_comment_word_above_a_time_line_is_a_name() {
    let vtt = "WEBVTT\n\nNOTE x\n00:01.000 --> 00:02.000\na&hellip; b&mdash;c\n\nNOTE\nyorum\n\n00:03.000 --> 00:04.000\nd\n";
    assert_eq!(plain(vtt, Vtt, Txt), "a… b—c\nd\n");
}

/// Süre dosyanın boyuyla doğru orantılıdır; kapanmayan yüz binlerce ayraç işi kilitlemez.
#[test]
fn hostile_files_do_not_take_long() {
    let many = 400_000;
    let one = |text: &str| format!("1\n00:00:01,000 --> 00:00:02,000\n{text}\n");
    let started = std::time::Instant::now();
    for (text, from) in [
        (one(&"<".repeat(many)), Srt),
        (one(&"<b".repeat(many)), Srt),
        (one(&"{\\".repeat(many)), Srt),
        (one(&"&".repeat(many)), Srt),
        (
            format!("WEBVTT\n\n00:01.000 --> 00:02.000\n{}\n", "<b".repeat(many)),
            Vtt,
        ),
        (
            ass(&format!(
                "Dialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,{}\n",
                "{\\".repeat(many)
            )),
            Ass,
        ),
        (one(&("<b> </b> ".repeat(many / 4) + "a")), Srt),
        (
            format!(
                "WEBVTT\n\n00:01.000 --> 00:02.000\n<00:01.500>{}",
                "x\n".repeat(many / 4)
            ) + &"\n00:03.000 --> 00:04.000\nx\n".repeat(many / 20),
            Vtt,
        ),
        (
            format!(
                "[V4+ Styles]\nFormat: {}\n{}\n[Events]\n{}",
                ",".repeat(many / 4),
                format!("Style: {}\n", "a".repeat(60)).repeat(1_500),
                "Dialogue: 0,0:00:01.00,0:00:02.00,a,,0,0,0,,a\n".repeat(1_500)
            ),
            Ass,
        ),
        // Hepsi aynı anda başlayan, süresiz altyazılar.
        ("00:00:01,000 --> 00:00:01,000\na\n".repeat(many / 4), Srt),
    ] {
        translate(&text, from, Txt).unwrap();
        translate(&text, from, Ass).unwrap();
    }
    assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());
}

/// Dosya kartı için yalnız dosyanın başına bakılır: büyük bir günlük dosyası listeyi bekletmesin.
#[test]
fn a_look_at_a_file_reads_only_its_beginning() {
    let d = tempfile::tempdir().unwrap();
    let put = |name: &str, text: String| {
        let p = d.path().join(name);
        std::fs::write(&p, text).unwrap();
        p
    };
    let stamps = "0:01 a\n0:05 b\n";
    assert!(has_times(&put("a.txt", stamps.into())));
    assert!(has_times(&put("mac.txt", stamps.replace('\n', "\r"))));
    let late = put("b.txt", "satır\n".repeat(300_000) + stamps);
    assert!(!has_times(&late));
    // İlk parça bir harfin ortasında biter; sağlam dosya eski sayılmaz.
    assert!(!needs_utf8(&put(
        "c.txt",
        format!("a{}", "ş".repeat(1_000_000))
    )));
    assert!(!needs_utf8(&late));
    // Kesilmemiş dosyanın son baytı atılmaz: tek Türkçe harf orada olabilir.
    let last = d.path().join("d.srt");
    std::fs::write(&last, b"1\n00:00:01,000 --> 00:00:02,000\nda\xf0").unwrap();
    assert!(needs_utf8(&last));
}

/// Rastgele bozulmuş dosya panik etmez, yazdığımız yeniden okunur.
#[test]
fn garbage_never_panics() {
    let mut seed = 7u64;
    let mut next = |n: usize| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) as usize % n
    };
    let vtt = "WEBVTT\n\nSTYLE\n::cue{}\n\n1\n00:01.000 --> 00:02.000 line:0 align:start\n<v Ali><c.red>a</c> &amp; <i>b\n\nNOTE x\n\n00:03.000 --> 00:04.000\nğ<00:03.500>ü\n";
    let ass = ass("Dialogue: 0,0:00:01.00,0:00:02.00,Eğik,,0,0,0,,{\\an8\\t(0,1,\\fs2)\\c&H0000FF&}a\\Nb{\\p1}m 0 0{\\p0}\\hc\nDialogue: 0,0:00:02.00,0:00:03.00,Üst,,0,0,0,,{\\r}ş\n");
    let timed = "Başlık\n0:01 a\n[0:02] b\n(0:03) c\n";
    let bits = [
        "{",
        "}",
        "\\",
        "<",
        ">",
        "&",
        ":",
        ",",
        "-->",
        "\n",
        "\r",
        "0",
        "9999999999",
        "\u{feff}",
        "ğ",
        "Format:",
        "[Events]",
        "Dialogue:",
    ];
    for round in 0..6_000 {
        let (seed, from) = [(TWO, Srt), (vtt, Vtt), (ass.as_str(), Ass), (timed, Txt)][round % 4];
        let mut text: Vec<char> = seed.chars().collect();
        for _ in 0..1 + next(8) {
            let at = next(text.len());
            match next(3) {
                0 => {
                    let end = (at + next(12)).min(text.len());
                    text.drain(at..end);
                }
                1 => drop(text.splice(at..at, bits[next(bits.len())].chars())),
                _ => text.swap(at, 0),
            }
            if text.is_empty() {
                break;
            }
        }
        let text: String = text.into_iter().collect();
        for to in [Srt, Vtt, Ass, Txt] {
            let Ok((out, _)) = translate(&text, from, to) else {
                continue;
            };
            if to != Txt {
                assert!(
                    translate(&out, to, Srt).is_ok(),
                    "{from:?} → {to:?}: {text:?}\n{out:?}"
                );
            }
        }
        encoding::decode(text.as_bytes());
    }
}
