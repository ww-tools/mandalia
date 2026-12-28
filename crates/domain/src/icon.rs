//! A product's picture for the browser tab: a ruffled petal with the first letter of its name, in a
//! color picked from the name. The letters are strokes, so it needs no font.

/// Fill, edge and letter, all of them Petal's colors. A light fill has a deep edge and a deep fill a
/// pale one, so that every petal stands out by day and in a dark tab bar.
const COLORS: [&str; 8] =
    ["f3a3ba b83b63 2c0f1a", "f0c56a 7a4612 2b1d05", "b7cf9c 4f6b3a 1c2a12", "9fcadd 2a556b 10222c", "b3202e f7b4ac fff8ee", "4d6a3f b9d39f fffaf4", "2a556b 9fcadd fffaf4", "7d3a66 f0b8d7 fffaf4"];

/// A to Z and 0 to 9 as strokes through points of a grid 5 wide and 7 high, two digits a point.
const LETTERS: [&str; 36] = [
    "0602204246 0444",
    "00304142330300 334445360600",
    "4130100105163645",
    "00204244260600",
    "40000646 0333",
    "400006 0333",
    "41301001051636454323",
    "0006 4046 0343",
    "1030 2026 1636",
    "4045361605",
    "0006 4004 1346",
    "000646",
    "0600234046",
    "06004640",
    "103041453616050110",
    "06003041423303",
    "103041453616050110 2446",
    "06003041423303 2346",
    "413010010213334445361605",
    "0040 2026",
    "000516364540",
    "002640",
    "0016233640",
    "0046 4006",
    "002340 2326",
    "00400646",
    "103041453616050110",
    "112026 1636",
    "01103041420646",
    "004023334445361605",
    "300444 3036",
    "400002324345361605",
    "301204051636454433 1304",
    "004016",
    "103041423313020110 1304051636454433",
    "423313020110304142442616",
];

/// The strokes of the name's first letter or digit. A name in another script gets a dot.
fn letter(name: &str) -> &'static str {
    let first = name.chars().find(|c| c.is_alphanumeric()).map(|c| match c.to_ascii_uppercase() {
        'Ä' | 'ä' => 'A',
        'Ö' | 'ö' => 'O',
        'Ü' | 'ü' => 'U',
        c => c,
    });
    let at = first.and_then(|c| "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789".find(c));
    at.map_or("2323", |i| LETTERS[i])
}

/// FNV-1a, begun at a number that gives the names of the first products five different colors.
fn colors(name: &str) -> &'static str {
    let hash = name.trim().to_lowercase().bytes().fold(0x811c_9df1_u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193));
    COLORS[(hash >> 29) as usize]
}

pub fn svg(name: &str) -> String {
    let mut part = colors(name).split(' ');
    let (fill, edge, ink) = (part.next().unwrap_or_default(), part.next().unwrap_or_default(), part.next().unwrap_or_default());
    let digit = |d: u8, from: u8| from + (d - b'0') * 5;
    let line = |s: &str| s.as_bytes().as_chunks::<2>().0.iter().enumerate().map(|(i, p)| format!("{}{} {}", if i == 0 { "M" } else { "L" }, digit(p[0], 22), digit(p[1], 14))).collect::<String>();
    let strokes: String = letter(name).split(' ').map(line).collect();
    let petal = "M32 63C13 55 2 40 3 23C4 9 13 2 22 6C26 0 38 0 42 6C51 2 60 9 61 23C62 40 51 55 32 63Z";
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"-1 -1 66 66\" aria-hidden=\"true\"><!-- design: a tab's picture cannot read the variables --><path d=\"{petal}\" fill=\"#{fill}\" stroke=\"#{edge}\" stroke-width=\"3\"/><path d=\"{strokes}\" fill=\"none\" stroke=\"#{ink}\" stroke-width=\"6\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/></svg>\n"
    )
}

/// What the page names as its picture for the tab.
pub fn named_in(html: &str) -> Option<&str> {
    html.split("<link ").skip(1).filter_map(|rest| rest.split('>').next()).find_map(|tag| {
        let rel = tag.split_once("rel=\"")?.1.split('"').next()?;
        rel.split(' ').any(|word| word == "icon").then(|| tag.split_once("href=\"")?.1.split(['"', '?', '#']).next())?
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TODAY: [&str; 5] = ["Paperwork", "Rift Study", "Nashor", "Petal", "Riftbound Card Library"];

    #[test]
    fn the_same_name_gives_the_same_drawing_and_todays_names_differ() {
        assert!(TODAY.iter().all(|n| svg(n) == svg(n)));
        let drawn: std::collections::BTreeSet<String> = TODAY.iter().map(|n| svg(n)).collect();
        let fills: std::collections::BTreeSet<&str> = TODAY.iter().map(|n| colors(n)).collect();
        assert_eq!((drawn.len(), fills.len()), (TODAY.len(), TODAY.len()), "{:?}", TODAY.map(|n| (n, colors(n))));
    }

    #[test]
    fn every_letter_is_drawn_inside_the_grid() {
        for points in LETTERS.iter().flat_map(|l| l.split(' ')) {
            assert!(points.len() % 2 == 0 && points.bytes().enumerate().all(|(i, b)| (b'0'..=if i % 2 == 0 { b'4' } else { b'6' }).contains(&b)), "{points}");
        }
        assert_eq!((letter("älter"), letter("中")), (letter("Apple"), "2323"));
    }

    #[test]
    fn the_picture_a_page_names_is_found() {
        let html = r#"<link rel="apple-touch-icon" href="/icon.png" /><link rel="shortcut icon" type="image/png" href="/own.png?v=2" />"#;
        assert_eq!(named_in(html), Some("/own.png"));
        assert_eq!(named_in(r#"<link rel="stylesheet" href="/a.css">"#), None);
    }
}
