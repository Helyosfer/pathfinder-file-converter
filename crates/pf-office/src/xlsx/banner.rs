//! Sayfanın üst ve alt bilgisi (`&L…&C…&R…`).

use std::fmt::Write;

use super::numfmt;
use super::paint::{num, Folio, Sheaf};
use super::pdf::Writer;
use super::plan::Plan;
use super::styles::{tinted, FontStyle};
use super::text::{baselines, wrap, Line, Run};
use crate::warning::Warning;
use crate::Locale;

impl Writer<'_, '_> {
    pub(super) fn banners(&mut self, out: &mut Sheaf, p: &Plan, folio: Folio) {
        let s = &p.sheet.setup;
        let both = match (&s.first, &s.even) {
            (Some(f), _) if folio.nth == 0 => f,
            (_, Some(e)) if folio.number.is_multiple_of(2) => e,
            _ => &(s.header.clone(), s.footer.clone()),
        };
        let k = if s.banner_fixed { 1.0 } else { p.scale };
        for (code, top) in [(&both.0, true), (&both.1, false)] {
            if !code.is_empty() {
                // `&G`: üst ve alt bilgideki resim çizilmiyor.
                if code.replace("&&", "").to_uppercase().contains("&G") {
                    self.warn.add(Warning::SheetImage);
                }
                self.banner(out, p, code, top, k, folio);
            }
        }
    }

    fn banner(&mut self, out: &mut Sheaf, p: &Plan, code: &str, top: bool, k: f64, folio: Folio) {
        let parts = self.sections(code, &p.name, folio);
        let lines: Vec<Vec<Line>> = parts
            .iter()
            .map(|r| wrap(&self.env, r, f64::INFINITY, 1.0))
            .collect();
        let tall = |l: &Vec<Line>| baselines(l)[l.len()] * k;
        let height = lines.iter().map(tall).fold(0.0, f64::max);
        let from = if top {
            p.margins[4]
        } else {
            p.paper.1 - p.margins[5] - height
        };
        let (left, right) = self
            .grid
            .banner(p.sheet.setup.banner_free, p.margins[0], p.margins[1]);
        let right = p.paper.0 - right;
        for (i, (runs, lines)) in parts.iter().zip(&lines).enumerate() {
            for (l, y) in lines.iter().zip(baselines(lines)) {
                let y = from + y * k;
                let (call, x) = match i {
                    0 => ("L", left),
                    1 => ("M", (left + right) / 2.0),
                    _ => ("R", right),
                };
                let text: String = l
                    .parts
                    .iter()
                    .map(|(i, t)| format!("#{}", self.run_code(out, &runs[*i].font, t, k)))
                    .collect();
                if !text.is_empty() {
                    let _ = writeln!(out.body, "{call}({}, {}, [{text}])", num(x), num(y));
                }
            }
        }
    }

    /// Sol, orta ve sağ bölümün yazıları.
    fn sections(&self, code: &str, sheet: &str, folio: Folio) -> [Vec<Run>; 3] {
        let plain = self.wb.styles.font(0);
        let plain = FontStyle {
            name: plain.name,
            size: plain.size,
            ..Default::default()
        };
        let mut parts = [vec![], vec![], vec![]];
        let mut at = 1;
        let mut style = plain.clone();
        let mut text = String::new();
        let flush = |text: &mut String, part: &mut Vec<Run>, f: &FontStyle| {
            if !text.is_empty() {
                part.push(Run {
                    text: std::mem::take(text),
                    font: f.clone(),
                });
            }
        };
        let mut c = code.chars().peekable();
        while let Some(ch) = c.next() {
            if ch != '&' {
                if ch != '\r' {
                    text.push(ch);
                }
                continue;
            }
            let Some(k) = c.next() else { break };
            match k.to_ascii_uppercase() {
                '&' => text.push('&'),
                'A' => text.push_str(sheet),
                'N' => text += &folio.total.to_string(),
                'P' => {
                    // `&P+2`: numaraya eklenir.
                    let mut n = folio.number as i64;
                    let mut ahead = c.clone();
                    if let Some(sign) = ahead.next().filter(|s| matches!(s, '+' | '-')) {
                        let digits: String =
                            ahead.take_while(char::is_ascii_digit).take(6).collect();
                        if let Ok(v) = digits.parse::<i64>() {
                            n += if sign == '+' { v } else { -v };
                            (0..=digits.len()).for_each(|_| {
                                c.next();
                            });
                        }
                    }
                    text += &n.to_string();
                }
                'F' => text += self.printing.file,
                'D' | 'T' => {
                    if let Some(serial) = self.printing.now.map(|n| n.serial()) {
                        let code = match (k.eq_ignore_ascii_case(&'D'), self.env.locale) {
                            (true, l) => numfmt::builtin(14, l),
                            (false, Locale::En) => "h:mm AM/PM".into(),
                            (false, Locale::Other(r)) => r.clock().into(),
                            (false, Locale::Tr) => "hh:mm".into(),
                        };
                        text += &numfmt::number(serial, &code, self.env.locale, false).text;
                    }
                }
                other => {
                    flush(&mut text, &mut parts[at], &style);
                    match other {
                        'L' | 'C' | 'R' => {
                            at = "LCR".find(other).unwrap_or(1);
                            style = plain.clone();
                        }
                        'B' => style.bold = !style.bold,
                        'I' => style.italic = !style.italic,
                        'U' | 'E' => style.underline = !style.underline,
                        'S' => style.strike = !style.strike,
                        'X' => style.raise = i8::from(style.raise != 1),
                        'Y' => style.raise = -i8::from(style.raise != -1),
                        '"' => {
                            let spec: String = c.by_ref().take_while(|x| *x != '"').collect();
                            let (name, kind) = spec.split_once(',').unwrap_or((&spec, ""));
                            if !name.is_empty() && name != "-" {
                                style.name = name.to_owned();
                            }
                            let kind = kind.to_lowercase();
                            style.bold = kind.contains("bold");
                            style.italic = kind.contains("italic") || kind.contains("oblique");
                        }
                        'K' => {
                            let spec: String = (0..6).filter_map(|_| c.next()).collect();
                            if let Some(color) = self.banner_color(&spec) {
                                style.color = Some(color);
                            }
                        }
                        d if d.is_ascii_digit() => {
                            let mut n = String::from(d);
                            while let Some(x) = c.next_if(char::is_ascii_digit) {
                                n.push(x);
                            }
                            style.size = n.parse().unwrap_or(style.size).clamp(1.0, 409.0);
                        }
                        // Dosya yolu ve resim yazılmaz.
                        _ => {}
                    }
                }
            }
        }
        flush(&mut text, &mut parts[at], &style);
        parts
    }

    /// `RRGGBB` ya da tema rengi ve tonu (`04-025`: dördüncü renk, %25 koyu).
    fn banner_color(&self, spec: &str) -> Option<String> {
        if spec.len() != 6 || !spec.is_ascii() {
            return None;
        }
        if spec.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Some(spec.to_owned());
        }
        let theme = self
            .wb
            .styles
            .palette
            .theme
            .get(spec[..2].parse::<usize>().ok()?)?;
        let tint: f64 = spec[2..].parse().ok()?;
        Some(tinted(theme, (tint / 100.0).clamp(-1.0, 1.0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xlsx::kit;
    use crate::{Moment, Printing};

    #[test]
    fn fields_are_filled_in() {
        let data = kit::book(
            r#"<sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData>"#,
            "",
            "",
        );
        kit::with_plan(&data, |w, _| {
            w.printing = Printing {
                file: "Kitap1.xlsx",
                now: Some(Moment {
                    year: 2026,
                    month: 3,
                    day: 9,
                    hour: 16,
                    minute: 5,
                    second: 0,
                }),
                ..w.printing
            };
            let folio = Folio {
                number: 3,
                nth: 0,
                total: 12,
            };
            let show = |code: &str| {
                w.sections(code, "Sayfa1", folio)
                    .map(|r| r.iter().map(|r| r.text.as_str()).collect::<String>())
            };
            assert_eq!(show("&P / &N"), ["", "3 / 12", ""]);
            assert_eq!(
                show("&L&A&C&F&R&D &T"),
                ["Sayfa1", "Kitap1.xlsx", "3/9/2026 4:05 PM"]
            );
            // Numaraya ekleme ve kaçış; bilinmeyen kod ve dosya yolu yazılmaz.
            assert_eq!(show("&P+2 &P-1&&&Z&G"), ["", "5 2&", ""]);
            let runs = w.sections("&\"Arial,Bold Italic\"&14&K01+000Ad&12 2026", "", folio);
            let f = &runs[1][0].font;
            assert_eq!(
                (f.name.as_str(), f.size, f.bold, f.italic),
                ("Arial", 14.0, true, true)
            );
            assert_eq!(f.color.as_deref(), Some("000000"));
            assert_eq!(
                (runs[1][1].text.as_str(), runs[1][1].font.size),
                (" 2026", 12.0)
            );
        });
    }

    #[test]
    fn a_picture_in_the_header_is_reported() {
        for (code, told) in [("&amp;L&amp;G", true), ("R&amp;&amp;G", false)] {
            let sheet = format!(
                r#"<sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData><headerFooter><oddHeader>{code}</oddHeader></headerFooter>"#
            );
            let folio = Folio {
                number: 1,
                nth: 0,
                total: 1,
            };
            let warned = kit::with_plan(&kit::book(&sheet, "", ""), |w, p| {
                w.banners(&mut Sheaf::default(), p, folio);
                std::mem::take(&mut *w.warn).into_vec()
            });
            assert_eq!(warned.contains(&Warning::SheetImage), told);
        }
    }
}
