//! Russian cardinal and ordinal numerals in every case, gender and number, as
//! `normalize_ru` needs them. Written here rather than taken from num2words2,
//! whose Russian is LGPL-2.1-only.

use super::{Case, Gender};
use num_bigint::BigInt;

/// Forms per case, in `Case::index` order: nom, gen, dat, acc, ins, loc.
type Forms = [&'static str; 6];

const ZERO: Forms = ["ноль", "нуля", "нулю", "ноль", "нулём", "нуле"];
const ONE_M: Forms = ["один", "одного", "одному", "один", "одним", "одном"];
const ONE_F: Forms = ["одна", "одной", "одной", "одну", "одной", "одной"];
const ONE_N: Forms = ["одно", "одного", "одному", "одно", "одним", "одном"];
const TWO_MN: Forms = ["два", "двух", "двум", "два", "двумя", "двух"];
const TWO_F: Forms = ["две", "двух", "двум", "две", "двумя", "двух"];

const UNITS: [Forms; 10] = [
    ZERO,
    ONE_M,
    TWO_MN,
    ["три", "трёх", "трём", "три", "тремя", "трёх"],
    ["четыре", "четырёх", "четырём", "четыре", "четырьмя", "четырёх"],
    ["пять", "пяти", "пяти", "пять", "пятью", "пяти"],
    ["шесть", "шести", "шести", "шесть", "шестью", "шести"],
    ["семь", "семи", "семи", "семь", "семью", "семи"],
    ["восемь", "восьми", "восьми", "восемь", "восемью", "восьми"],
    ["девять", "девяти", "девяти", "девять", "девятью", "девяти"],
];

const TEENS: [Forms; 10] = [
    ["десять", "десяти", "десяти", "десять", "десятью", "десяти"],
    ["одиннадцать", "одиннадцати", "одиннадцати", "одиннадцать", "одиннадцатью", "одиннадцати"],
    ["двенадцать", "двенадцати", "двенадцати", "двенадцать", "двенадцатью", "двенадцати"],
    ["тринадцать", "тринадцати", "тринадцати", "тринадцать", "тринадцатью", "тринадцати"],
    ["четырнадцать", "четырнадцати", "четырнадцати", "четырнадцать", "четырнадцатью", "четырнадцати"],
    ["пятнадцать", "пятнадцати", "пятнадцати", "пятнадцать", "пятнадцатью", "пятнадцати"],
    ["шестнадцать", "шестнадцати", "шестнадцати", "шестнадцать", "шестнадцатью", "шестнадцати"],
    ["семнадцать", "семнадцати", "семнадцати", "семнадцать", "семнадцатью", "семнадцати"],
    ["восемнадцать", "восемнадцати", "восемнадцати", "восемнадцать", "восемнадцатью", "восемнадцати"],
    ["девятнадцать", "девятнадцати", "девятнадцати", "девятнадцать", "девятнадцатью", "девятнадцати"],
];

const TENS: [Forms; 10] = [
    ["", "", "", "", "", ""],
    ["", "", "", "", "", ""],
    ["двадцать", "двадцати", "двадцати", "двадцать", "двадцатью", "двадцати"],
    ["тридцать", "тридцати", "тридцати", "тридцать", "тридцатью", "тридцати"],
    ["сорок", "сорока", "сорока", "сорок", "сорока", "сорока"],
    ["пятьдесят", "пятидесяти", "пятидесяти", "пятьдесят", "пятьюдесятью", "пятидесяти"],
    ["шестьдесят", "шестидесяти", "шестидесяти", "шестьдесят", "шестьюдесятью", "шестидесяти"],
    ["семьдесят", "семидесяти", "семидесяти", "семьдесят", "семьюдесятью", "семидесяти"],
    ["восемьдесят", "восьмидесяти", "восьмидесяти", "восемьдесят", "восемьюдесятью", "восьмидесяти"],
    ["девяносто", "девяноста", "девяноста", "девяносто", "девяноста", "девяноста"],
];

const HUNDREDS: [Forms; 10] = [
    ["", "", "", "", "", ""],
    ["сто", "ста", "ста", "сто", "ста", "ста"],
    ["двести", "двухсот", "двумстам", "двести", "двумястами", "двухстах"],
    ["триста", "трёхсот", "трёмстам", "триста", "тремястами", "трёхстах"],
    ["четыреста", "четырёхсот", "четырёмстам", "четыреста", "четырьмястами", "четырёхстах"],
    ["пятьсот", "пятисот", "пятистам", "пятьсот", "пятьюстами", "пятистах"],
    ["шестьсот", "шестисот", "шестистам", "шестьсот", "шестьюстами", "шестистах"],
    ["семьсот", "семисот", "семистам", "семьсот", "семьюстами", "семистах"],
    ["восемьсот", "восьмисот", "восьмистам", "восемьсот", "восемьюстами", "восьмистах"],
    ["девятьсот", "девятисот", "девятистам", "девятьсот", "девятьюстами", "девятистах"],
];

/// A scale word: its gender, singular and plural forms and ordinal stem.
struct Scale {
    gender: Gender,
    singular: Forms,
    plural: Forms,
    ordinal: &'static str,
}

/// Thousand, million, billion, trillion: the scale of triad 1, 2, 3, 4.
const SCALES: [Scale; 4] = [
    Scale {
        gender: Gender::Fem,
        singular: ["тысяча", "тысячи", "тысяче", "тысячу", "тысячей", "тысяче"],
        plural: ["тысячи", "тысяч", "тысячам", "тысячи", "тысячами", "тысячах"],
        ordinal: "тысячн",
    },
    Scale {
        gender: Gender::Masc,
        singular: ["миллион", "миллиона", "миллиону", "миллион", "миллионом", "миллионе"],
        plural: ["миллионы", "миллионов", "миллионам", "миллионы", "миллионами", "миллионах"],
        ordinal: "миллионн",
    },
    Scale {
        gender: Gender::Masc,
        singular: ["миллиард", "миллиарда", "миллиарду", "миллиард", "миллиардом", "миллиарде"],
        plural: ["миллиарды", "миллиардов", "миллиардам", "миллиарды", "миллиардами", "миллиардах"],
        ordinal: "миллиардн",
    },
    Scale {
        gender: Gender::Masc,
        singular: ["триллион", "триллиона", "триллиону", "триллион", "триллионом", "триллионе"],
        plural: ["триллионы", "триллионов", "триллионам", "триллионы", "триллионами", "триллионах"],
        ordinal: "триллионн",
    },
];

/// Digits of a number this module can read: up to the trillions.
fn small(n: &BigInt) -> Option<u64> {
    n.to_string().parse::<u64>().ok().filter(|n| *n < 1_000_000_000_000_000)
}

fn unit_forms(digit: u64, gender: Gender) -> Forms {
    match (digit, gender) {
        (1, Gender::Fem) => ONE_F,
        (1, Gender::Neut) => ONE_N,
        (2, Gender::Fem) => TWO_F,
        _ => UNITS[digit as usize],
    }
}

/// The words of 1..=999 in `case`. `animate` makes the accusative of a
/// count ending in one, and of two to four alone, the genitive.
fn triad(n: u64, case: Case, gender: Gender, animate: bool) -> Vec<&'static str> {
    let (hundreds, rest) = (n / 100, n % 100);
    let mut words = Vec::new();
    if hundreds > 0 {
        words.push(HUNDREDS[hundreds as usize][case.index()]);
    }
    if (10..20).contains(&rest) {
        words.push(TEENS[(rest - 10) as usize][case.index()]);
    } else {
        let (tens, units) = (rest / 10, rest % 10);
        if tens > 0 {
            words.push(TENS[tens as usize][case.index()]);
        }
        if units > 0 {
            let alone = n == units;
            let index = if case == Case::Acc && animate && (units == 1 || (alone && units <= 4)) {
                Case::Gen.index()
            } else {
                case.index()
            };
            words.push(unit_forms(units, gender)[index]);
        }
    }
    words
}

/// The scale word after a count of `count` in `case`.
fn scale_form(scale: &Scale, count: u64, case: Case) -> &'static str {
    let (last2, last) = (count % 100, count % 10);
    let one = last == 1 && last2 != 11;
    match case {
        Case::Nom | Case::Acc if one => scale.singular[case.index()],
        Case::Nom | Case::Acc if (2..=4).contains(&last) && !(12..=14).contains(&last2) => scale.singular[Case::Gen.index()],
        Case::Nom | Case::Acc => scale.plural[Case::Gen.index()],
        _ if one => scale.singular[case.index()],
        _ => scale.plural[case.index()],
    }
}

/// Triads from the highest: (scale index or None for units, value).
fn triads(n: u64) -> Vec<(Option<usize>, u64)> {
    let mut parts = Vec::new();
    let mut rest = n;
    let mut level: usize = 0;
    while rest > 0 {
        parts.push((level.checked_sub(1), rest % 1000));
        rest /= 1000;
        level += 1;
    }
    parts.reverse();
    parts
}

fn cardinal_words(n: u64, case: Case, gender: Gender, animate: bool) -> String {
    if n == 0 {
        return ZERO[case.index()].to_string();
    }
    let mut words: Vec<&str> = Vec::new();
    for (scale, value) in triads(n) {
        if value == 0 {
            continue;
        }
        match scale {
            None => words.extend(triad(value, case, gender, animate)),
            Some(index) => {
                let scale = &SCALES[index];
                // «тысяча», not «одна тысяча»; a million keeps its «один».
                if !(value == 1 && index == 0) {
                    words.extend(triad(value, case, scale.gender, false));
                }
                words.push(scale_form(scale, value, case));
            }
        }
    }
    words.join(" ")
}

/// Количественное числительное: «двух», «одну», «пятью».
pub fn cardinal(n: &BigInt, case: Case, gender: Gender, animate: bool) -> String {
    let negative = n.sign() == num_bigint::Sign::Minus;
    let abs = if negative { -n.clone() } else { n.clone() };
    let words = small(&abs).map_or_else(|| abs.to_string(), |value| cardinal_words(value, case, gender, animate));
    if negative { format!("минус {words}") } else { words }
}

/// Adjective endings of an ordinal stem, by gender then plural, per case.
fn ordinal_ending(stressed_end: bool, case: Case, gender: Gender, plural: bool) -> &'static str {
    let forms: Forms = if plural {
        ["ые", "ых", "ым", "ые", "ыми", "ых"]
    } else {
        match gender {
            Gender::Masc => [if stressed_end { "ой" } else { "ый" }, "ого", "ому", if stressed_end { "ой" } else { "ый" }, "ым", "ом"],
            Gender::Fem => ["ая", "ой", "ой", "ую", "ой", "ой"],
            Gender::Neut => ["ое", "ого", "ому", "ое", "ым", "ом"],
        }
    };
    forms[case.index()]
}

fn third(case: Case, gender: Gender, plural: bool) -> String {
    let forms: Forms = if plural {
        ["третьи", "третьих", "третьим", "третьи", "третьими", "третьих"]
    } else {
        match gender {
            Gender::Masc => ["третий", "третьего", "третьему", "третий", "третьим", "третьем"],
            Gender::Fem => ["третья", "третьей", "третьей", "третью", "третьей", "третьей"],
            Gender::Neut => ["третье", "третьего", "третьему", "третье", "третьим", "третьем"],
        }
    };
    forms[case.index()].to_string()
}

/// The ordinal stem of 1..=19, 20..=90 by ten or 100..=900 by hundred, and
/// whether its masculine ends in a stressed «-ой».
fn ordinal_stem(n: u64) -> (&'static str, bool) {
    match n {
        0 => ("нулев", true),
        1 => ("перв", false),
        2 => ("втор", true),
        4 => ("четвёрт", false),
        5 => ("пят", false),
        6 => ("шест", true),
        7 => ("седьм", true),
        8 => ("восьм", true),
        9 => ("девят", false),
        10 => ("десят", false),
        11 => ("одиннадцат", false),
        12 => ("двенадцат", false),
        13 => ("тринадцат", false),
        14 => ("четырнадцат", false),
        15 => ("пятнадцат", false),
        16 => ("шестнадцат", false),
        17 => ("семнадцат", false),
        18 => ("восемнадцат", false),
        19 => ("девятнадцат", false),
        20 => ("двадцат", false),
        30 => ("тридцат", false),
        40 => ("сороков", true),
        50 => ("пятидесят", false),
        60 => ("шестидесят", false),
        70 => ("семидесят", false),
        80 => ("восьмидесят", false),
        90 => ("девяност", false),
        100 => ("сот", false),
        200 => ("двухсот", false),
        300 => ("трёхсот", false),
        400 => ("четырёхсот", false),
        500 => ("пятисот", false),
        600 => ("шестисот", false),
        700 => ("семисот", false),
        800 => ("восьмисот", false),
        900 => ("девятисот", false),
        _ => ("", false),
    }
}

fn ordinal_word(part: u64, case: Case, gender: Gender, plural: bool) -> String {
    if part == 3 {
        return third(case, gender, plural);
    }
    let (stem, stressed) = ordinal_stem(part);
    format!("{stem}{}", ordinal_ending(stressed, case, gender, plural))
}

/// The genitive of a count fused into a scale ordinal: «двух», «двадцатипяти», «сто».
fn fused_count(value: u64) -> String {
    if value == 1 {
        return String::new();
    }
    if value == 100 {
        return "сто".into();
    }
    triad(value, Case::Gen, Gender::Masc, false).concat()
}

/// Порядковое числительное: «двадцать шестом», «десятого», «девяностых».
pub fn ordinal(n: &BigInt, case: Case, gender: Gender, plural: bool) -> String {
    let Some(value) = small(n).filter(|_| n.sign() != num_bigint::Sign::Minus) else {
        return n.to_string();
    };
    if value == 0 {
        return ordinal_word(0, case, gender, plural);
    }
    let parts = triads(value);
    let last = parts.iter().rposition(|(_, v)| *v != 0).unwrap_or(0);
    let mut words: Vec<String> = Vec::new();
    for (index, (scale, part)) in parts.iter().enumerate() {
        if *part == 0 {
            continue;
        }
        if index < last {
            words.push(cardinal_words(
                *part * 1000u64.pow(scale.map_or(0, |s| s as u32 + 1)),
                Case::Nom,
                Gender::Masc,
                false,
            ));
            continue;
        }
        match scale {
            // A whole number of thousands or millions: «двухтысячный».
            Some(scale) => {
                let stem = SCALES[*scale].ordinal;
                words.push(format!("{}{stem}{}", fused_count(*part), ordinal_ending(false, case, gender, plural)));
            }
            None => {
                let (hundreds, rest) = (part / 100 * 100, part % 100);
                let (tens, units) = if (10..20).contains(&rest) { (rest, 0) } else { (rest / 10 * 10, rest % 10) };
                let last_piece = if units > 0 { units } else if tens > 0 { tens } else { hundreds };
                if hundreds > 0 && last_piece != hundreds {
                    words.push(HUNDREDS[(hundreds / 100) as usize][0].to_string());
                }
                if tens > 0 && last_piece != tens {
                    words.push(TENS[(tens / 10) as usize][0].to_string());
                }
                words.push(ordinal_word(last_piece, case, gender, plural));
            }
        }
    }
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(n: i64) -> BigInt {
        BigInt::from(n)
    }

    #[test]
    fn cardinals_take_case_gender_and_animacy() {
        assert_eq!(cardinal(&b(2), Case::Gen, Gender::Masc, false), "двух");
        assert_eq!(cardinal(&b(1), Case::Acc, Gender::Fem, false), "одну");
        assert_eq!(cardinal(&b(2), Case::Acc, Gender::Masc, false), "два");
        assert_eq!(cardinal(&b(2), Case::Acc, Gender::Masc, true), "двух");
        assert_eq!(cardinal(&b(22), Case::Acc, Gender::Masc, true), "двадцать два");
        assert_eq!(cardinal(&b(21), Case::Acc, Gender::Masc, true), "двадцать одного");
        assert_eq!(cardinal(&b(21), Case::Nom, Gender::Fem, false), "двадцать одна");
        assert_eq!(cardinal(&b(235), Case::Ins, Gender::Masc, false), "двумястами тридцатью пятью");
        assert_eq!(cardinal(&b(1000), Case::Nom, Gender::Masc, false), "тысяча");
        assert_eq!(cardinal(&b(2024), Case::Gen, Gender::Masc, false), "двух тысяч двадцати четырёх");
        assert_eq!(cardinal(&b(5_000_001), Case::Nom, Gender::Masc, false), "пять миллионов один");
        assert_eq!(cardinal(&b(1_001_000), Case::Dat, Gender::Masc, false), "одному миллиону тысяче");
        assert_eq!(cardinal(&b(-5), Case::Nom, Gender::Masc, false), "минус пять");
        assert_eq!(cardinal(&b(0), Case::Ins, Gender::Masc, false), "нулём");
    }

    #[test]
    fn ordinals_decline_only_their_last_word() {
        assert_eq!(ordinal(&b(2026), Case::Loc, Gender::Masc, false), "две тысячи двадцать шестом");
        assert_eq!(ordinal(&b(10), Case::Nom, Gender::Neut, false), "десятое");
        assert_eq!(ordinal(&b(1990), Case::Gen, Gender::Masc, true), "тысяча девятьсот девяностых");
        assert_eq!(ordinal(&b(10), Case::Gen, Gender::Fem, true), "десятых");
        assert_eq!(ordinal(&b(3), Case::Gen, Gender::Fem, false), "третьей");
        assert_eq!(ordinal(&b(2), Case::Nom, Gender::Masc, false), "второй");
        assert_eq!(ordinal(&b(40), Case::Nom, Gender::Masc, false), "сороковой");
        assert_eq!(ordinal(&b(2000), Case::Loc, Gender::Masc, false), "двухтысячном");
        assert_eq!(ordinal(&b(1000), Case::Nom, Gender::Masc, false), "тысячный");
        assert_eq!(ordinal(&b(100), Case::Nom, Gender::Fem, false), "сотая");
        assert_eq!(ordinal(&b(25_000), Case::Nom, Gender::Masc, false), "двадцатипятитысячный");
        assert_eq!(ordinal(&b(113), Case::Nom, Gender::Masc, false), "сто тринадцатый");
        assert_eq!(ordinal(&b(1_000_000), Case::Nom, Gender::Masc, false), "миллионный");
    }
}
