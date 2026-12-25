# Bundled fonts

Used to lay out Word, Excel, PowerPoint and OpenDocument files. The license texts next to the fonts
are shipped with every package (`licenses/app/fonts/`).

| Files | License | Text |
|---|---|---|
| Carlito*.ttf | SIL Open Font License 1.1 | `LICENSE-Carlito.txt` |
| Caladea*.ttf | Apache License 2.0 | `LICENSE-Caladea.txt` |
| Liberation{Sans,Serif,Mono}*.ttf (2.1.5) | SIL Open Font License 1.1 | `LICENSE-Liberation.txt` |
| PathfinderNarrowSans*.ttf | SIL Open Font License 1.1 | `LICENSE-Liberation.txt` |
| DejaVuSans*.ttf (2.37) | Bitstream Vera and Arev licenses | `LICENSE-DejaVu.txt` |
| STIXTwoMath-Regular.ttf (2.12) | SIL Open Font License 1.1 | `LICENSE-STIX-OFL.txt` |

The files are unmodified except Pathfinder Narrow Sans: Liberation Sans, condensed to the widths of
Arial Narrow by `scripts/fonts/make-narrow.py`. Liberation Sans Narrow is not used: its
last release (1.07) carries the GPL-based Liberation Fonts license, not the OFL.
`STIXTwoMath-Regular.ttf` (https://github.com/stipub/stixfonts) draws the equations of Word files.

`satir-olculeri.txt`, `harf-genislikleri.txt` and `harf-araliklari.txt` hold only numbers: the line heights,
letter widths and kerning of fonts that Word documents often use but that are *not* bundled, so that lines and pages break where they do in Word.
The line heights come from docx4j's `word-line-metrics.properties` (Apache License 2.0,
https://github.com/plutext/docx4j; its notice is shipped in `licenses/app/data/`). The letter widths were read from the width tables of PDF files written by
Word, from the fonts in https://github.com/google/fonts (SIL Open Font License 1.1, Apache License 2.0 and
Ubuntu Font Licence) and, for Segoe UI, from https://github.com/microsoft/Selawik (SIL Open Font License 1.1).
The kerning of Aptos was read from the letter positions in PDF files written by Word.
`formul-olculeri.txt` holds the numbers that equations are laid out with: the constants, letter widths and heights
of Cambria Math, read from the fonts embedded in openly licensed PDF files written by Word.
