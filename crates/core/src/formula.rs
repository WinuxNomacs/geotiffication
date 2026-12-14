//! Formulas over the values of pixels, such as `A - B` or `if(A > 100, A, nodata)`.
//!
//! A pixel without data is not a number while a formula is worked out, and so is every result that it has part in.

use std::fmt;
use std::iter;
use std::ops::Range;

use crate::error::{Error, Result, printable};
use crate::raster::{Raster, Window};

/// The most letters in a formula.
const LONGEST: usize = 10_000;

/// How deep brackets, signs and functions can lie in each other.
const DEEPEST: usize = 100;

/// How many pixels are worked out at once: few enough to stay in the fast memory of a processor.
const BLOCK: usize = 1024;

/// What to compute from the values of pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Formula {
    text: String,
    /// In the order to work them out: each takes its values from the top of a stack, and leaves one there.
    steps: Vec<Step>,
    names: Vec<Name>,
}

/// Why a text is not a formula.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mistake {
    /// The bytes of the text that are wrong.
    pub place: Range<usize>,
    /// The same for people: the number of the first letter, counted from 1.
    letter: usize,
    message: String,
}

impl fmt::Display for Mistake {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "at character {}: {}", self.letter, self.message)
    }
}

impl std::error::Error for Mistake {}

impl From<Mistake> for Error {
    fn from(mistake: Mistake) -> Self {
        Error::new(format!("the formula is wrong {mistake}"))
    }
}

/// A band as the formula calls it.
#[derive(Debug, Clone, PartialEq)]
struct Name {
    text: String,
    is_quoted: bool,
    /// After an `@`.
    band: Option<usize>,
    place: Range<usize>,
}

/// A file that a formula can use.
#[derive(Clone, Copy)]
pub struct Named<'a> {
    pub name: &'a str,
    pub raster: &'a Raster,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    Constant(f64),
    /// One of the names.
    Band(usize),
    One(One),
    Two(Two),
    /// The last of three values where the first is 0, otherwise the second.
    Choose,
    /// The first value, or the second where that is missing.
    IfMissing,
    /// A value, and the two ranges to take it from and to.
    Rescale,
}

/// Works on one value.
#[derive(Debug, Clone, Copy, PartialEq)]
enum One {
    Minus,
    Not,
    Abs,
    Sqrt,
    Ln,
    Log10,
    Exp,
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
}

/// Works on two values.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Two {
    Plus,
    Minus,
    Times,
    Over,
    Power,
    Less,
    LessOrSame,
    More,
    MoreOrSame,
    Same,
    Other,
    And,
    Or,
    Min,
    Max,
    Atan2,
    Round,
}

impl Step {
    /// How many values it takes from the stack.
    fn takes(self) -> usize {
        match self {
            Step::Constant(_) | Step::Band(_) => 0,
            Step::One(_) => 1,
            Step::Two(_) | Step::IfMissing => 2,
            Step::Choose => 3,
            Step::Rescale => 5,
        }
    }
}

impl One {
    fn apply(self, value: f64) -> f64 {
        match self {
            One::Minus => -value,
            One::Not if value.is_nan() => value,
            One::Not => truth(value == 0.0),
            One::Abs => value.abs(),
            // All of these are no number where they are not defined, except the logarithm of 0.
            One::Sqrt => value.sqrt(),
            One::Ln if value == 0.0 => f64::NAN,
            One::Ln => value.ln(),
            One::Log10 if value == 0.0 => f64::NAN,
            One::Log10 => value.log10(),
            One::Exp => value.exp(),
            One::Sin => value.sin(),
            One::Cos => value.cos(),
            One::Tan => value.tan(),
            One::Asin => value.asin(),
            One::Acos => value.acos(),
            One::Atan => value.atan(),
        }
    }
}

impl Two {
    /// Neither value is missing.
    fn apply(self, one: f64, other: f64) -> f64 {
        match self {
            Two::Plus => one + other,
            Two::Minus => one - other,
            Two::Times => one * other,
            Two::Over if other == 0.0 => f64::NAN,
            Two::Over => one / other,
            // A division by zero in other clothes.
            Two::Power if one == 0.0 && other < 0.0 => f64::NAN,
            Two::Power => one.powf(other),
            Two::Less => truth(one < other),
            Two::LessOrSame => truth(one <= other),
            Two::More => truth(one > other),
            Two::MoreOrSame => truth(one >= other),
            Two::Same => truth(one == other),
            Two::Other => truth(one != other),
            Two::And => truth(one != 0.0 && other != 0.0),
            Two::Or => truth(one != 0.0 || other != 0.0),
            Two::Min => one.min(other),
            Two::Max => one.max(other),
            Two::Atan2 => one.atan2(other),
            Two::Round if other > 0.0 => (one / other).round() * other,
            Two::Round => f64::NAN,
        }
    }

    fn is_truth(self) -> bool {
        use Two::{And, Less, LessOrSame, More, MoreOrSame, Or, Other, Same};
        [Less, LessOrSame, More, MoreOrSame, Same, Other, And, Or].contains(&self)
    }
}

fn truth(is_true: bool) -> f64 {
    f64::from(u8::from(is_true))
}

impl Formula {
    pub fn parse(text: &str) -> std::result::Result<Self, Mistake> {
        let mut reader = Reader {
            text,
            at: 0,
            token: Token::End,
            place: 0..0,
            depth: 0,
            steps: Vec::new(),
            names: Vec::new(),
        };
        if text.chars().count() > LONGEST {
            let message = format!("a formula has at most {LONGEST} characters");
            return Err(reader.mistake(0..text.len(), message));
        }
        reader.advance()?;
        if reader.token == Token::End {
            return Err(reader.mistake(0..text.len(), "there is no formula yet"));
        }
        reader.either()?;
        if reader.token != Token::End {
            return Err(reader.unexpected("an operator such as + is missing before"));
        }
        if reader.names.is_empty() {
            let message = "it uses no file: A stands for the first one, and B for the second";
            return Err(reader.mistake(0..text.len(), message));
        }
        Ok(Formula {
            text: text.to_owned(),
            steps: reader.steps,
            names: reader.names,
        })
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// The places of the files that it uses among those with these names, each once. Nothing has to be opened to find out.
    pub fn uses(&self, files: &[&str]) -> Read<Vec<usize>> {
        let mut used = Vec::new();
        for name in &self.names {
            let file = self.file(name, files)?;
            if !used.contains(&file) {
                used.push(file);
            }
        }
        Ok(used)
    }

    /// Finds out which bands the names stand for. A single letter is a file by its order, and anything else the name of one.
    pub(crate) fn bind(&self, files: &[Named]) -> Result<Program> {
        let mut inputs: Vec<(usize, usize)> = Vec::new();
        let mut of_names = Vec::new();
        let called: Vec<&str> = files.iter().map(|file| file.name).collect();
        for name in &self.names {
            let file = self.file(name, &called)?;
            let input = (file, self.band(name, files[file].raster)?);
            let place = inputs.iter().position(|known| *known == input);
            of_names.push(place.unwrap_or_else(|| {
                inputs.push(input);
                inputs.len() - 1
            }));
        }
        let steps = (self.steps.iter())
            .map(|step| match *step {
                Step::Band(name) => Step::Band(of_names[name]),
                other => other,
            })
            .collect();
        Ok(Program { steps, inputs })
    }

    fn wrong(&self, name: &Name, message: String) -> Mistake {
        Mistake::new(&self.text, name.place.clone(), message)
    }

    /// The place of the file that a name stands for.
    fn file(&self, name: &Name, files: &[&str]) -> Read<usize> {
        let shown = printable(&name.text);
        match letter(&name.text).filter(|_| !name.is_quoted) {
            Some(index) if index < files.len() => Ok(index),
            Some(_) => {
                let count = match files.len() {
                    1 => "there is only one file, A".to_owned(),
                    count => format!("there are only {count} files"),
                };
                Err(self.wrong(name, format!("no file is called {shown}: {count}")))
            }
            None => {
                let mut called = (files.iter().enumerate()).filter(|(_, it)| **it == name.text);
                match (called.next(), called.next()) {
                    (Some((index, _)), None) => Ok(index),
                    (Some(_), Some(_)) => {
                        Err(self.wrong(name, format!("more than one file is called {shown}")))
                    }
                    (None, _) => Err(self.wrong(name, format!("no file is called {shown}"))),
                }
            }
        }
    }

    fn band(&self, name: &Name, raster: &Raster) -> Read<usize> {
        let shown = printable(&name.text);
        let band = name.band.unwrap_or(1);
        match raster.info().bands.get(band.wrapping_sub(1)) {
            None => Err(self.wrong(name, format!("{shown} has no band {band}"))),
            Some(about) if about.is_complex() => {
                let message = format!(
                    "band {band} of {shown} holds complex numbers, which cannot be computed with"
                );
                Err(self.wrong(name, message))
            }
            Some(_) => Ok(band),
        }
    }
}

/// The place in the alphabet of a name that is one letter.
fn letter(name: &str) -> Option<usize> {
    match name.as_bytes() {
        [letter] if letter.is_ascii_alphabetic() => {
            Some(usize::from(letter.to_ascii_uppercase() - b'A'))
        }
        _ => None,
    }
}

/// A formula for certain files.
pub(crate) struct Program {
    steps: Vec<Step>,
    /// The file and the band of each value that it takes.
    pub(crate) inputs: Vec<(usize, usize)>,
}

/// The pixels in which something can have data.
#[derive(Clone, Copy)]
enum Reach {
    Everywhere,
    Within(Window),
    Nowhere,
}

impl Reach {
    /// Where both have data.
    fn and(self, other: Reach) -> Reach {
        match (self, other) {
            (Reach::Everywhere, reach) | (reach, Reach::Everywhere) => reach,
            (Reach::Within(one), Reach::Within(other)) => {
                one.overlap(other).map_or(Reach::Nowhere, Reach::Within)
            }
            _ => Reach::Nowhere,
        }
    }

    /// Around all pixels where one of them has data.
    fn or(self, other: Reach) -> Reach {
        match (self, other) {
            (Reach::Nowhere, reach) | (reach, Reach::Nowhere) => reach,
            (Reach::Within(one), Reach::Within(other)) => Reach::Within(one.around(other)),
            _ => Reach::Everywhere,
        }
    }
}

impl Program {
    /// The part of a grid that can hold data, where the inputs lie in these parts of it. `None` when there is none.
    pub(crate) fn reach(&self, inputs: &[Window]) -> Option<Window> {
        let mut stack: Vec<Reach> = Vec::new();
        for step in &self.steps {
            let taken = stack.split_off(stack.len() - step.takes());
            stack.push(match (step, &taken[..]) {
                (Step::Constant(value), _) if value.is_nan() => Reach::Nowhere,
                (Step::Band(input), _) => Reach::Within(inputs[*input]),
                (Step::Choose, &[condition, one, other]) => condition.and(one.or(other)),
                (Step::IfMissing, &[one, other]) => one.or(other),
                _ => taken.into_iter().fold(Reach::Everywhere, Reach::and),
            });
        }
        match stack[0] {
            Reach::Within(window) => Some(window),
            Reach::Nowhere => None,
            Reach::Everywhere => inputs.iter().copied().reduce(Window::around),
        }
    }

    /// Whether it says yes or no: 1 or 0.
    pub(crate) fn is_truth(&self) -> bool {
        match self.steps.last() {
            Some(Step::One(One::Not)) => true,
            Some(Step::Two(two)) => two.is_truth(),
            _ => false,
        }
    }

    /// Whether a pixel can miss a value though none of the inputs does. Where numbers grow beyond all bounds, any formula can.
    pub(crate) fn can_make_gaps(&self) -> bool {
        self.steps.iter().any(|step| match step {
            Step::Constant(value) => value.is_nan(),
            Step::Rescale => true,
            Step::One(one) => {
                use One::{Acos, Asin, Cos, Exp, Ln, Log10, Sin, Sqrt, Tan};
                [Sqrt, Ln, Log10, Exp, Sin, Cos, Tan, Asin, Acos].contains(one)
            }
            Step::Two(two) => [Two::Over, Two::Power, Two::Round].contains(two),
            _ => false,
        })
    }

    /// Works it out for as many pixels as `result` has. `inputs` holds the values of one input after the other.
    pub(crate) fn run(&self, inputs: &[f64], from: usize, result: &mut [f64]) {
        let count = inputs.len() / self.inputs.len();
        let mut stack: Vec<[f64; BLOCK]> = Vec::new();
        for (index, result) in result.chunks_mut(BLOCK).enumerate() {
            let first = from + index * BLOCK;
            let length = result.len();
            let mut height = 0;
            for step in &self.steps {
                let base = height - step.takes();
                if stack.len() <= base {
                    stack.push([0.0; BLOCK]);
                }
                let (own, others) = stack[base..].split_first_mut().expect("just made");
                let own = &mut own[..length];
                match *step {
                    Step::Constant(value) => own.fill(value),
                    Step::Band(input) => {
                        own.copy_from_slice(&inputs[input * count + first..][..length]);
                    }
                    Step::One(one) => own.iter_mut().for_each(|value| *value = one.apply(*value)),
                    Step::Two(two) => two_values(two, own, &others[0]),
                    Step::IfMissing => {
                        for (own, &other) in iter::zip(own, &others[0]) {
                            if own.is_nan() {
                                *own = other;
                            }
                        }
                    }
                    Step::Choose => {
                        for (index, own) in own.iter_mut().enumerate() {
                            *own = match *own {
                                condition if condition.is_nan() => condition,
                                0.0 => others[1][index],
                                _ => others[0][index],
                            };
                        }
                    }
                    Step::Rescale => {
                        for (index, own) in own.iter_mut().enumerate() {
                            let [low, high, new_low, new_high] =
                                [0, 1, 2, 3].map(|it| others[it][index]);
                            *own = match low == high {
                                true => f64::NAN,
                                false => {
                                    new_low + (*own - low) / (high - low) * (new_high - new_low)
                                }
                            };
                        }
                    }
                }
                height = base + 1;
            }
            result.copy_from_slice(&stack[0][..length]);
        }
    }
}

/// With one loop for each of the common ones, which the compiler makes quick.
fn two_values(two: Two, own: &mut [f64], others: &[f64]) {
    fn each(own: &mut [f64], others: &[f64], work: impl Fn(f64, f64) -> f64) {
        for (own, &other) in iter::zip(own, others) {
            *own = work(*own, other);
        }
    }
    match two {
        Two::Plus => each(own, others, |one, other| one + other),
        Two::Minus => each(own, others, |one, other| one - other),
        Two::Times => each(own, others, |one, other| one * other),
        _ => each(own, others, |one, other| {
            match one.is_nan() || other.is_nan() {
                true => f64::NAN,
                false => two.apply(one, other),
            }
        }),
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Number(f64),
    Word(String),
    /// A name in quotes.
    Quoted(String),
    Sign(&'static str),
    End,
}

/// Longer ones first, where one begins like another.
const SIGNS: [&str; 18] = [
    "<=", ">=", "<>", "!=", "==", "<", ">", "=", "+", "-", "*", "/", "^", "(", ")", ",", "@", "!",
];

/// Reads a formula from left to right, one token ahead.
struct Reader<'a> {
    text: &'a str,
    /// Where the next token begins.
    at: usize,
    token: Token,
    place: Range<usize>,
    depth: usize,
    steps: Vec<Step>,
    names: Vec<Name>,
}

type Read<T> = std::result::Result<T, Mistake>;

impl Mistake {
    fn new(text: &str, place: Range<usize>, message: impl Into<String>) -> Self {
        Mistake {
            letter: text[..place.start].chars().count() + 1,
            place,
            message: message.into(),
        }
    }
}

impl Reader<'_> {
    fn mistake(&self, place: Range<usize>, message: impl Into<String>) -> Mistake {
        Mistake::new(self.text, place, message)
    }

    /// Says what is wrong before or with the current token.
    fn unexpected(&self, problem: &str) -> Mistake {
        let token = match &self.token {
            Token::End => "the end".to_owned(),
            _ => format!("\"{}\"", printable(&self.text[self.place.clone()])),
        };
        self.mistake(self.place.clone(), format!("{problem} {token}"))
    }

    fn advance(&mut self) -> Read<()> {
        let rest = &self.text[self.at..];
        let start = self.at + rest.len() - rest.trim_start().len();
        let rest = &self.text[start..];
        let Some(first) = rest.chars().next() else {
            (self.token, self.place) = (Token::End, start..start);
            return Ok(());
        };
        let (token, length) = if first.is_ascii_digit() || first == '.' {
            let length = number_length(rest);
            match rest[..length].parse::<f64>() {
                Ok(value) if value.is_finite() => (Token::Number(value), length),
                _ => {
                    let message = format!("{} is not a number", &rest[..length]);
                    return Err(self.mistake(start..start + length, message));
                }
            }
        } else if first.is_alphabetic() || first == '_' {
            let is_part = |it: char| it.is_alphanumeric() || it == '_';
            let length = rest.find(|it| !is_part(it)).unwrap_or(rest.len());
            (Token::Word(rest[..length].to_owned()), length)
        } else if first == '"' {
            let Some(length) = rest[1..].find('"') else {
                return Err(self.mistake(start..self.text.len(), "the quote has no end"));
            };
            (Token::Quoted(rest[1..=length].to_owned()), length + 2)
        } else if let Some(sign) = SIGNS.iter().find(|sign| rest.starts_with(**sign)) {
            (Token::Sign(sign), sign.len())
        } else {
            let message = match printable(&first.to_string()) {
                shown if shown.is_empty() => "this character means nothing here".to_owned(),
                shown => format!("\"{shown}\" means nothing here"),
            };
            return Err(self.mistake(start..start + first.len_utf8(), message));
        };
        self.token = token;
        self.place = start..start + length;
        self.at = start + length;
        Ok(())
    }

    /// Goes past a sign, if it is next.
    fn takes(&mut self, sign: &str) -> Read<bool> {
        let is_next = self.token == Token::Sign(sign_named(sign));
        if is_next {
            self.advance()?;
        }
        Ok(is_next)
    }

    fn takes_word(&mut self, wanted: &str) -> Read<bool> {
        let is_next = matches!(&self.token, Token::Word(word) if word.eq_ignore_ascii_case(wanted));
        if is_next {
            self.advance()?;
        }
        Ok(is_next)
    }

    /// Reads something that lies inside another.
    fn deeper(&mut self, read: impl FnOnce(&mut Self) -> Read<()>) -> Read<()> {
        self.depth += 1;
        if self.depth > DEEPEST {
            let message =
                format!("more than {DEEPEST} brackets, signs or functions lie in each other");
            return Err(self.mistake(self.place.clone(), message));
        }
        read(self)?;
        self.depth -= 1;
        Ok(())
    }

    fn either(&mut self) -> Read<()> {
        self.both()?;
        while self.takes_word("or")? {
            self.both()?;
            self.steps.push(Step::Two(Two::Or));
        }
        Ok(())
    }

    fn both(&mut self) -> Read<()> {
        self.not()?;
        while self.takes_word("and")? {
            self.not()?;
            self.steps.push(Step::Two(Two::And));
        }
        Ok(())
    }

    fn not(&mut self) -> Read<()> {
        if self.takes_word("not")? {
            self.deeper(Self::not)?;
            self.steps.push(Step::One(One::Not));
            return Ok(());
        }
        self.comparison()
    }

    fn comparison(&mut self) -> Read<()> {
        self.sum()?;
        let Some(comparison) = self.compares() else {
            return Ok(());
        };
        self.advance()?;
        self.sum()?;
        self.steps.push(Step::Two(comparison));
        if self.compares().is_some() {
            let message = "only two values can be compared: write A > 1 AND A < 5";
            return Err(self.mistake(self.place.clone(), message));
        }
        Ok(())
    }

    fn compares(&self) -> Option<Two> {
        match self.token {
            Token::Sign("<") => Some(Two::Less),
            Token::Sign("<=") => Some(Two::LessOrSame),
            Token::Sign(">") => Some(Two::More),
            Token::Sign(">=") => Some(Two::MoreOrSame),
            Token::Sign("=" | "==") => Some(Two::Same),
            Token::Sign("!=" | "<>") => Some(Two::Other),
            _ => None,
        }
    }

    fn sum(&mut self) -> Read<()> {
        self.product()?;
        loop {
            let two = match self.token {
                Token::Sign("+") => Two::Plus,
                Token::Sign("-") => Two::Minus,
                _ => return Ok(()),
            };
            self.advance()?;
            self.product()?;
            self.steps.push(Step::Two(two));
        }
    }

    fn product(&mut self) -> Read<()> {
        self.signed()?;
        loop {
            let two = match self.token {
                Token::Sign("*") => Two::Times,
                Token::Sign("/") => Two::Over,
                _ => return Ok(()),
            };
            self.advance()?;
            self.signed()?;
            self.steps.push(Step::Two(two));
        }
    }

    /// A power binds closer than the sign before it, so `-2^2` is -4.
    fn signed(&mut self) -> Read<()> {
        if self.takes("-")? {
            self.deeper(Self::signed)?;
            self.steps.push(Step::One(One::Minus));
            return Ok(());
        }
        if self.takes("+")? {
            return self.deeper(Self::signed);
        }
        self.value()?;
        if self.takes("^")? {
            self.deeper(Self::signed)?;
            self.steps.push(Step::Two(Two::Power));
        }
        Ok(())
    }

    fn value(&mut self) -> Read<()> {
        let place = self.place.clone();
        match self.token.clone() {
            Token::Number(value) => {
                self.advance()?;
                self.steps.push(Step::Constant(value));
                Ok(())
            }
            Token::Sign("(") => {
                self.advance()?;
                self.deeper(Self::either)?;
                self.close()
            }
            Token::Quoted(text) => {
                self.advance()?;
                self.quoted_name(&text, place)
            }
            Token::Word(word) => {
                let lower = word.to_lowercase();
                if ["and", "or", "not"].contains(&lower.as_str()) {
                    return Err(self.unexpected("a value is missing before"));
                }
                self.advance()?;
                if self.token == Token::Sign("(") {
                    return self.deeper(|it| it.function(&lower, &word, place));
                }
                match lower.as_str() {
                    "pi" => self.steps.push(Step::Constant(std::f64::consts::PI)),
                    "nodata" => self.steps.push(Step::Constant(f64::NAN)),
                    _ => {
                        let band = self.band()?;
                        return self.name(word, false, band, place);
                    }
                }
                Ok(())
            }
            _ => Err(self.unexpected("a value is missing before")),
        }
    }

    fn close(&mut self) -> Read<()> {
        match self.takes(")")? {
            true => Ok(()),
            false => Err(self.unexpected("a closing bracket is missing before")),
        }
    }

    /// The number after an `@`, if there is one.
    fn band(&mut self) -> Read<Option<usize>> {
        if !self.takes("@")? {
            return Ok(None);
        }
        match self.token {
            Token::Number(number) if number >= 1.0 && number.fract() == 0.0 => {
                self.advance()?;
                Ok(Some(number as usize))
            }
            _ => Err(self.unexpected("the number of a band, such as A@2, is missing before")),
        }
    }

    /// As QGIS writes it, the band is inside the quotes. An `@` without a number after it belongs to the name.
    fn quoted_name(&mut self, text: &str, place: Range<usize>) -> Read<()> {
        let inside = (text.rsplit_once('@'))
            .and_then(|(name, band)| Some((name, band.parse().ok().filter(|band| *band > 0)?)));
        let (name, band) = match inside {
            Some((name, band)) => (name, Some(band)),
            None => (text, self.band()?),
        };
        self.name(name.to_owned(), true, band, place)
    }

    fn name(
        &mut self,
        text: String,
        is_quoted: bool,
        band: Option<usize>,
        place: Range<usize>,
    ) -> Read<()> {
        self.steps.push(Step::Band(self.names.len()));
        self.names.push(Name {
            text,
            is_quoted,
            band,
            place,
        });
        Ok(())
    }

    /// `name` is in small letters, and `written` as it is in the formula. The bracket is next.
    fn function(&mut self, name: &str, written: &str, place: Range<usize>) -> Read<()> {
        // With the fewest and the most values that it takes.
        let (step, fewest, most) = match name {
            "if" => (Step::Choose, 3, 3),
            "ifmissing" => (Step::IfMissing, 2, 2),
            "min" => (Step::Two(Two::Min), 2, usize::MAX),
            "max" => (Step::Two(Two::Max), 2, usize::MAX),
            "abs" => (Step::One(One::Abs), 1, 1),
            "sqrt" => (Step::One(One::Sqrt), 1, 1),
            "ln" => (Step::One(One::Ln), 1, 1),
            "log10" => (Step::One(One::Log10), 1, 1),
            "exp" => (Step::One(One::Exp), 1, 1),
            "sin" => (Step::One(One::Sin), 1, 1),
            "cos" => (Step::One(One::Cos), 1, 1),
            "tan" => (Step::One(One::Tan), 1, 1),
            "asin" => (Step::One(One::Asin), 1, 1),
            "acos" => (Step::One(One::Acos), 1, 1),
            "atan" => (Step::One(One::Atan), 1, 1),
            "atan2" => (Step::Two(Two::Atan2), 2, 2),
            "round" => (Step::Two(Two::Round), 1, 2),
            "rescale" => (Step::Rescale, 5, 5),
            _ => {
                return Err(self.mistake(place, format!("there is no function {written}")));
            }
        };
        self.advance()?;
        let mut count = 0;
        if self.token != Token::Sign(")") {
            loop {
                self.either()?;
                count += 1;
                // So that many values need no more memory than two.
                if most == usize::MAX && count > 1 {
                    self.steps.push(step);
                }
                if !self.takes(",")? {
                    break;
                }
            }
        }
        self.close()?;
        if !(fewest..=most).contains(&count) {
            let takes = match (fewest, most) {
                (1, 1) => "one value".to_owned(),
                (fewest, usize::MAX) => format!("{fewest} values or more"),
                (fewest, most) if fewest == most => format!("{fewest} values"),
                (fewest, most) => format!("{fewest} or {most} values"),
            };
            let message =
                format!("{written} takes {takes}, with commas between them, and has {count}");
            return Err(self.mistake(place, message));
        }
        if name == "round" && count == 1 {
            self.steps.push(Step::Constant(1.0));
        }
        if most != usize::MAX {
            self.steps.push(step);
        }
        Ok(())
    }
}

/// The same sign as the list has it.
fn sign_named(sign: &str) -> &'static str {
    (SIGNS.iter().find(|known| **known == sign)).expect("only known signs are asked for")
}

/// How much of the text, which begins with one, belongs to a number. Too much rather than too little, so that `1.2.3` is wrong.
fn number_length(text: &str) -> usize {
    let mut before = ' ';
    text.find(|it: char| {
        let is_exponent = matches!(before, 'e' | 'E') && matches!(it, '+' | '-');
        before = it;
        !(it.is_alphanumeric() || it == '.' || is_exponent)
    })
    .unwrap_or(text.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Works a formula out for one pixel, where A is the first value, B the second, and so on.
    fn result(text: &str, values: &[f64]) -> f64 {
        let formula = Formula::parse(text).unwrap_or_else(|mistake| panic!("{text}: {mistake}"));
        let inputs = (formula.names.iter())
            .map(|name| (letter(&name.text).unwrap(), 1))
            .collect();
        let program = Program {
            steps: formula.steps.clone(),
            inputs,
        };
        let inputs: Vec<f64> = (program.inputs.iter())
            .map(|&(file, _)| values[file])
            .collect();
        let mut result = [0.0];
        program.run(&inputs, 0, &mut result);
        result[0]
    }

    fn mistake(text: &str) -> (usize, String) {
        let mistake = Formula::parse(text).unwrap_err();
        assert!(text.get(mistake.place.clone()).is_some(), "{text}");
        (mistake.letter, mistake.message)
    }

    #[test]
    fn signs_bind_as_in_mathematics() {
        for (formula, expected) in [
            ("A + 2 * 3", 11.0),
            ("(A + 2) * 3", 21.0),
            ("A - 2 - 1", 2.0),
            ("A / 2 / 5", 0.5),
            ("-2^2 + 0*A", -4.0),
            ("2^3^2 + 0*A", 512.0),
            ("2^-1 + 0*A", 0.5),
            ("2 * -A", -10.0),
            ("--A", 5.0),
            ("+A", 5.0),
            ("1 + A > 5 AND 2 < 3", 1.0),
            ("NOT A = 5", 0.0),
            ("NOT A > 9 AND A > 1", 1.0),
            ("1 OR 0 AND 0*A", 1.0),
            ("(1 OR 0) AND 0*A", 0.0),
            ("1e3 + 1.5E-1 + .5 + 0*A", 1000.65),
            ("a", 5.0),
        ] {
            assert_eq!(result(formula, &[5.0]), expected, "{formula}");
        }
    }

    #[test]
    fn the_files_that_a_formula_uses_are_known_before_they_are_opened() {
        let files = ["dsm", "photo", "dtm"];
        let uses = |text: &str| Formula::parse(text).unwrap().uses(&files);
        assert_eq!(uses("\"dtm@1\" - \"dsm\" + dtm@2").unwrap(), [2, 0]);
        assert_eq!(uses("B * 2").unwrap(), [1]);
        let problem = uses("dsm - \"dem@1\"").unwrap_err().to_string();
        assert_eq!(problem, "at character 7: no file is called dem");
    }

    #[test]
    fn comparisons_say_one_or_nothing() {
        for (formula, expected) in [
            ("A < B", [1.0, 0.0, 0.0]),
            ("A <= B", [1.0, 1.0, 0.0]),
            ("A > B", [0.0, 0.0, 1.0]),
            ("A >= B", [0.0, 1.0, 1.0]),
            ("A = B", [0.0, 1.0, 0.0]),
            ("A == B", [0.0, 1.0, 0.0]),
            ("A != B", [1.0, 0.0, 1.0]),
            ("A <> B", [1.0, 0.0, 1.0]),
        ] {
            let results = [1.0, 2.0, 3.0].map(|a| result(formula, &[a, 2.0]));
            assert_eq!(results, expected, "{formula}");
        }
    }

    #[test]
    fn functions_give_what_their_names_say() {
        let close = |formula: &str, expected: f64| {
            let found = result(formula, &[2.5]);
            assert!((found - expected).abs() < 1e-12, "{formula}: {found}");
        };
        close("if(A > 2, 10, 20)", 10.0);
        close("IF(A > 3, 10, 20)", 20.0);
        close("min(A, 7, 1, 3)", 1.0);
        close("max(A, 7, 1, 3)", 7.0);
        close("abs(-A)", 2.5);
        close("sqrt(A * 10)", 5.0);
        close("ln(exp(A))", 2.5);
        close("log10(A * 400)", 3.0);
        close("sin(pi / 6) + 0*A", 0.5);
        close("cos(pi / 3) + 0*A", 0.5);
        close("tan(pi / 4) + 0*A", 1.0);
        close("asin(0.5) * 6 / pi + 0*A", 1.0);
        close("acos(0.5) * 3 / pi + 0*A", 1.0);
        close("atan(1) * 4 / pi + 0*A", 1.0);
        close("atan2(1, -1) * 4 / pi + 0*A", 3.0);
        close("round(A)", 3.0);
        close("round(-A)", -3.0);
        close("round(A + 0.01, 0.25)", 2.5);
        close("rescale(A, 0, 10, 100, 200)", 125.0);
        close("rescale(A, 0, 1, 0, 255)", 637.5);
    }

    #[test]
    fn a_missing_value_makes_the_result_missing_unless_it_does_not_count() {
        let gap = f64::NAN;
        for formula in [
            "A + B",
            "B * 0",
            "B ^ 0",
            "1 ^ B",
            "min(A, B)",
            "max(B, A)",
            "A > B",
            "B != A",
            "NOT B",
            "A OR B",
            "0 AND B",
            "if(B, 1, 1)",
            "if(A, B, 1)",
            "if(0, 1, B)",
            "ifmissing(B, B)",
            "round(A, B)",
            "rescale(A, 0, B, 0, 1)",
            "atan2(A, B)",
            "nodata + A",
        ] {
            assert!(result(formula, &[5.0, gap]).is_nan(), "{formula}");
        }
        for (formula, expected) in [
            ("if(A, 1, B)", 1.0),
            ("if(A = 0, B, 2)", 2.0),
            ("ifmissing(B, 7)", 7.0),
            ("ifmissing(A, B)", 5.0),
            ("if(A > 1, A, nodata)", 5.0),
        ] {
            assert_eq!(result(formula, &[5.0, gap]), expected, "{formula}");
        }
    }

    #[test]
    fn what_is_not_defined_holds_no_data() {
        for formula in [
            "1 / A",
            "A / A",
            "0 ^ -1 + A",
            "(-8) ^ (1/3) + A",
            "sqrt(A - 1)",
            "ln(A)",
            "ln(A - 1)",
            "log10(A)",
            "log10(A - 1)",
            "asin(A + 2)",
            "acos(A + 2)",
            "round(5, A)",
            "round(5, A - 1)",
            "rescale(1, A, A, 0, 1)",
        ] {
            assert!(result(formula, &[0.0]).is_nan(), "{formula}");
        }
        assert_eq!(result("A ^ 2", &[-3.0]), 9.0);
        assert_eq!(result("A ^ 0", &[0.0]), 1.0);
        // Too large is another matter: it is told, rather than hidden.
        assert_eq!(result("exp(A)", &[1000.0]), f64::INFINITY);
    }

    #[test]
    fn a_mistake_says_where_it_is() {
        for (formula, letter, message) in [
            ("", 1, "there is no formula yet"),
            ("  ", 1, "there is no formula yet"),
            ("A +", 4, "a value is missing before the end"),
            ("A + * 2", 5, "a value is missing before \"*\""),
            ("A B", 3, "an operator such as + is missing before \"B\""),
            ("2A", 1, "2A is not a number"),
            ("A + 1.2.3", 5, "1.2.3 is not a number"),
            ("A * 1e999", 5, "1e999 is not a number"),
            ("(A + 1", 7, "a closing bracket is missing before the end"),
            ("A + 1)", 6, "an operator such as + is missing before \")\""),
            ("é + wrong(A)", 5, "there is no function wrong"),
            ("A & B", 3, "\"&\" means nothing here"),
            ("\"dsm", 1, "the quote has no end"),
            (
                "A@0",
                3,
                "the number of a band, such as A@2, is missing before \"0\"",
            ),
            (
                "A@1.5",
                3,
                "the number of a band, such as A@2, is missing before \"1.5\"",
            ),
            ("A AND", 6, "a value is missing before the end"),
            ("AND A", 1, "a value is missing before \"AND\""),
            (
                "1 < A < 5",
                7,
                "only two values can be compared: write A > 1 AND A < 5",
            ),
            (
                "if(A, 1)",
                1,
                "if takes 3 values, with commas between them, and has 2",
            ),
            (
                "min(A)",
                1,
                "min takes 2 values or more, with commas between them, and has 1",
            ),
            (
                "abs()",
                1,
                "abs takes one value, with commas between them, and has 0",
            ),
            (
                "round(A, 1, 2)",
                1,
                "round takes 1 or 2 values, with commas between them, and has 3",
            ),
            (
                "1 + 2",
                1,
                "it uses no file: A stands for the first one, and B for the second",
            ),
        ] {
            assert_eq!(mistake(formula), (letter, message.to_owned()), "{formula}");
        }
        assert_eq!(
            Error::from(Formula::parse("A +").unwrap_err()).to_string(),
            "the formula is wrong at character 4: a value is missing before the end"
        );
    }

    #[test]
    fn a_hostile_formula_is_refused_before_it_can_harm() {
        let deep = |text: &str, count: usize| text.repeat(count);
        for formula in [
            deep("(", 9_000),
            deep("-", 9_000),
            deep("NOT ", 2_000),
            deep("abs(", 2_000),
            deep("2^", 4_000),
            deep("if(1,", 1_500),
        ] {
            let (_, message) = mistake(&formula);
            assert!(message.contains("lie in each other"), "{message}");
        }
        assert!(mistake(&deep("A+", 10_000)).1.contains("at most 10000"));
        // Long without being deep is fine.
        assert_eq!(result(&format!("{}A", deep("A+", 4_000)), &[1.0]), 4_001.0);
        assert_eq!(result(&format!("min({}A)", deep("A,", 4_000)), &[1.0]), 1.0);
        // As deep as is allowed.
        let nested = format!("{}A{}", deep("(", 100), deep(")", 100));
        assert_eq!(result(&nested, &[3.0]), 3.0);
        assert!(Formula::parse(&format!("({nested})")).is_err());
    }

    #[test]
    fn many_pixels_are_each_worked_out_from_their_own_values() {
        let formula = Formula::parse("if(A > B, A - B, A * B)").unwrap();
        let program = Program {
            steps: formula.steps,
            inputs: vec![(0, 1), (1, 1), (0, 1), (1, 1), (0, 1), (1, 1)],
        };
        let count = 2 * BLOCK + 77;
        let a = |index: usize| (index % 10) as f64;
        let b = |index: usize| (index % 7) as f64;
        let inputs: Vec<f64> = (0..6)
            .flat_map(|input| {
                (0..count).map(move |index| if input % 2 == 0 { a(index) } else { b(index) })
            })
            .collect();
        // Also when the work begins somewhere else than at the first pixel.
        for from in [0, 100] {
            let mut result = vec![0.0; count - from];
            program.run(&inputs, from, &mut result);
            for (index, found) in (from..).zip(result) {
                let (a, b) = (a(index), b(index));
                assert_eq!(found, if a > b { a - b } else { a * b }, "{index}");
            }
        }
    }

    #[test]
    fn a_result_reaches_as_far_as_it_can_have_data() {
        let window = |x: usize, width: usize| Window {
            x,
            y: 0,
            width,
            height: 5,
        };
        let reach = |text: &str, inputs: &[Window]| {
            let formula = Formula::parse(text).unwrap();
            let program = Program {
                steps: formula.steps,
                inputs: Vec::new(),
            };
            program.reach(inputs)
        };
        let (a, b) = (window(0, 10), window(6, 10));
        assert_eq!(reach("A - B", &[a, b]), Some(window(6, 4)));
        assert_eq!(reach("A + ifmissing(B, 0)", &[a, b]), Some(a));
        assert_eq!(reach("ifmissing(A, B)", &[a, b]), Some(window(0, 16)));
        assert_eq!(reach("ifmissing(A, 0)", &[a]), Some(a));
        assert_eq!(reach("if(A > 1, B, nodata)", &[a, b]), Some(window(6, 4)));
        assert_eq!(reach("if(A > 1, 1, B)", &[a, b]), Some(a));
        assert_eq!(reach("-A * 2", &[a]), Some(a));
        assert_eq!(reach("A + B", &[a, window(20, 3)]), None);
        assert_eq!(reach("A + nodata", &[a]), None);
    }
}
