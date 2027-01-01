//! "Search and play" games, described by a small text:
//!
//! ```text
//! game_name: roblox
//! game_question: string, game_name
//! return_list: a command that prints a JSON list
//! on_list_play_click: a command to start the chosen entry
//! ```
//!
//! `#set-variable:NAME#` in a command stands for an answer or, when an entry
//! was clicked, for one of that entry's fields.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::script::web_address;

/// A real-world recipe to test with.
#[cfg(test)]
pub const EXAMPLE: &str = r#"game_name: Roblox
game_question: string, game_name, Which game?

return_list: set "Q=#set-variable:game_name#" && powershell -NoProfile -Command "ConvertTo-Json -Compress @((irm ('https://apis.roblox.com/search-api/omni-search?pageType=all&sessionId='+[guid]::NewGuid()+'&searchQuery='+[uri]::EscapeDataString($env:Q.Trim()))).searchResults | where contentGroupType -eq 'Game' | foreach contents | select -First 10 name,rootPlaceId,playerCount)"

on_list_play_click: start "" "roblox://placeId=#set-variable:rootPlaceId#"
"#;

const MARK: &str = "#set-variable:";
const MAX_ROWS: usize = 200;

#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    /// Only numbers are accepted.
    pub number: bool,
    pub variable: String,
    pub label: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recipe {
    pub name: String,
    pub questions: Vec<Question>,
    pub list: String,
    pub play: String,
}

pub type Answers = BTreeMap<String, String>;

/// `playerCount` or `player_count` as "Player count".
fn humanize(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        match c {
            '_' | '-' => out.push(' '),
            c if c.is_uppercase() && !out.is_empty() => {
                out.push(' ');
                out.extend(c.to_lowercase());
            }
            c if out.is_empty() => out.extend(c.to_uppercase()),
            c => out.push(c),
        }
    }
    out
}

fn is_name(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

/// The variables a command refers to.
fn variables(command: &str) -> Result<Vec<&str>, String> {
    let mut found = Vec::new();
    for part in command.split(MARK).skip(1) {
        let name = part.split_once('#').map_or("", |(name, _)| name);
        if !is_name(name) {
            return Err("write variables as #set-variable:name#".into());
        }
        found.push(name);
    }
    Ok(found)
}

impl Recipe {
    pub fn parse(text: &str) -> Result<Self, String> {
        const KEYS: [&str; 4] = [
            "game_name",
            "game_question",
            "return_list",
            "on_list_play_click",
        ];
        // Commands may continue on the lines below their key.
        let mut entries: Vec<(&str, String)> = Vec::new();
        for line in text.lines() {
            let key = line.split_once(':').and_then(|(key, rest)| {
                let key = KEYS.into_iter().find(|k| *k == key.trim())?;
                Some((key, rest.trim().to_owned()))
            });
            match (key, entries.last_mut()) {
                (Some(entry), _) => entries.push(entry),
                (None, _) if line.trim().is_empty() => {}
                (None, Some((_, value))) => {
                    if !value.is_empty() {
                        value.push('\n');
                    }
                    value.push_str(line.trim());
                }
                (None, None) => {
                    return Err(format!("start with one of: {}", KEYS.join(", ")));
                }
            }
        }

        let mut recipe = Self::default();
        for (key, value) in entries {
            let single = match key {
                "game_question" => {
                    recipe.questions.push(question(&value)?);
                    continue;
                }
                "game_name" => &mut recipe.name,
                "return_list" => &mut recipe.list,
                _ => &mut recipe.play,
            };
            if !single.is_empty() {
                return Err(format!("{key} is there twice"));
            }
            *single = value;
        }
        if recipe.list.is_empty() {
            return Err("return_list is missing".into());
        }
        if recipe.play.is_empty() {
            return Err("on_list_play_click is missing".into());
        }
        for name in variables(&recipe.list)? {
            if !recipe.questions.iter().any(|q| q.variable == name) {
                return Err(format!("no game_question sets \"{name}\""));
            }
        }
        // The fields of an entry are only known once the list has arrived.
        variables(&recipe.play)?;
        Ok(recipe)
    }

    /// The command that prints the list.
    pub fn list_command(&self, answers: &Answers) -> Result<String, String> {
        fill(&self.list, answers, None)
    }

    /// The command that starts `row`.
    pub fn play_command(&self, answers: &Answers, row: &Row) -> Result<String, String> {
        fill(&self.play, answers, Some(row))
    }
}

fn question(value: &str) -> Result<Question, String> {
    let mut parts = value.splitn(3, ',').map(str::trim);
    let kind = parts.next().unwrap_or_default();
    let variable = parts.next().unwrap_or_default();
    let number = match kind {
        "string" | "text" => false,
        "number" => true,
        _ => return Err("game_question starts with string or number".into()),
    };
    if !is_name(variable) {
        return Err("write game_question as: string, variable_name".into());
    }
    let label = parts.next().filter(|label| !label.is_empty());
    Ok(Question {
        number,
        variable: variable.into(),
        label: label.map_or_else(|| humanize(variable), str::to_owned),
    })
}

/// Puts values into a command without letting them become part of it.
fn fill(command: &str, answers: &Answers, row: Option<&Row>) -> Result<String, String> {
    let lines: Result<Vec<_>, _> = command
        .lines()
        .map(|line| fill_line(line, answers, row))
        .collect();
    Ok(lines?.join("\n"))
}

/// Makes a value fit in: the line so far, the variable, its value and whether
/// that came from the list.
type Escape = dyn Fn(&str, &str, String, bool) -> Result<String, String>;

fn fill_line(line: &str, answers: &Answers, row: Option<&Row>) -> Result<String, String> {
    let value = |name: &str| -> Result<(String, bool), String> {
        if let Some(field) = row.and_then(|row| row.fields.get(name)) {
            return Ok((field.clone(), true));
        }
        let answer = answers.get(name).map(|a| (a.trim().to_owned(), false));
        answer.ok_or_else(|| format!("nothing is called \"{name}\" here"))
    };
    let assemble = |escape: &Escape| {
        let mut out = String::new();
        let mut rest = line;
        while let Some((before, after)) = rest.split_once(MARK) {
            let (name, after) = after.split_once('#').ok_or("a variable has no end")?;
            out.push_str(before);
            let (text, foreign) = value(name)?;
            out.push_str(&escape(&out, name, text, foreign)?);
            rest = after;
        }
        out.push_str(rest);
        Ok::<_, String>(out)
    };

    // A line that only opens a web page never reaches the command interpreter
    // unquoted, so its address may contain anything an address can.
    let plain = assemble(&|_, _, text, _| Ok(text))?;
    if web_address(line).is_some() && web_address(&plain).is_some() {
        return Ok(plain);
    }
    assemble(&|before, name, text, foreign| {
        if foreign || cfg!(not(windows)) {
            // From the internet: refuse what could be read as a command.
            let harmless = |c: char| {
                c.is_alphanumeric()
                    || matches!(
                        c,
                        ' ' | '-' | '_' | '.' | ',' | ':' | '/' | '?' | '=' | '+' | '@' | '~'
                    )
            };
            return match text.chars().find(|&c| !harmless(c)) {
                None => Ok(text),
                Some(c) => Err(format!(
                    "{name} contains {c:?}, which is not safe to put in a command"
                )),
            };
        }
        let quoted = before.matches('"').count() % 2 == 1;
        Ok(for_batch(&text, quoted))
    })
}

/// The user's own words, kept as plain text in a batch file.
fn for_batch(text: &str, quoted: bool) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            // There is no way to write a quote that every program understands.
            '"' => {}
            c if c.is_control() => {}
            '%' => out.push_str("%%"),
            '&' | '|' | '<' | '>' | '^' | '(' | ')' if !quoted => {
                out.push('^');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out
}

/// One entry of the list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub title: String,
    /// The other fields, ready to show.
    pub details: String,
    fields: BTreeMap<String, String>,
}

/// Reads what the list command printed.
pub fn rows(output: &str) -> Result<Vec<Row>, String> {
    let text = output.trim_start_matches('\u{feff}').trim();
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let value: Value = serde_json::from_str(text).map_err(|_| {
        let start: String = text.chars().take(200).collect();
        format!("the command did not print a JSON list, but: {start}")
    })?;
    let items = match value {
        Value::Array(items) => items,
        Value::Null => Vec::new(),
        // Older PowerShells sometimes wrap a list like this.
        Value::Object(mut wrapped) if wrapped.len() == 2 && wrapped.contains_key("Count") => {
            match wrapped.remove("value") {
                Some(Value::Array(items)) => items,
                _ => return Err("the command did not print a list".into()),
            }
        }
        one => vec![one],
    };
    Ok(items.iter().filter_map(row).take(MAX_ROWS).collect())
}

fn scalar(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(yes) => Some(yes.to_string()),
        _ => None,
    }
}

/// 570690 as "570,690".
fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn row(item: &Value) -> Option<Row> {
    let Value::Object(object) = item else {
        let name = scalar(item)?;
        return Some(Row {
            title: name.clone(),
            details: String::new(),
            fields: BTreeMap::from([("name".into(), name)]),
        });
    };
    let titled = ["name", "title"]
        .into_iter()
        .find(|key| object.get(*key).is_some_and(Value::is_string))
        .or_else(|| {
            object
                .iter()
                .find(|f| f.1.is_string())
                .map(|f| f.0.as_str())
        });
    let fields: BTreeMap<String, String> = object
        .iter()
        .filter_map(|(key, value)| Some((key.clone(), scalar(value)?)))
        .collect();
    let first = fields.values().next()?;
    let title = titled.and_then(|key| fields.get(key)).unwrap_or(first);
    let details: Vec<String> = object
        .iter()
        // Ids are for the command, not for reading.
        .filter(|(key, _)| Some(key.as_str()) != titled && !key.to_lowercase().ends_with("id"))
        .filter_map(|(key, value)| {
            let text = match value.as_u64() {
                Some(number) => grouped(number),
                None => scalar(value)?,
            };
            (!text.is_empty()).then(|| format!("{}: {text}", humanize(key)))
        })
        .collect();
    Some(Row {
        title: title.clone(),
        details: details.join("  ·  "),
        fields,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answers(text: &str) -> Answers {
        Answers::from([("game_name".into(), text.into())])
    }

    fn one(json: &str) -> Row {
        rows(json).unwrap().remove(0)
    }

    #[test]
    fn reads_the_example() {
        let recipe = Recipe::parse(EXAMPLE).unwrap();
        assert_eq!(recipe.name, "Roblox");
        assert_eq!(recipe.questions.len(), 1);
        assert_eq!(recipe.questions[0].label, "Which game?");
        let row =
            one(r#"[{"name":"Brookhaven 🏡RP","rootPlaceId":4924922222,"playerCount":570690}]"#);
        assert_eq!(row.title, "Brookhaven 🏡RP");
        assert_eq!(row.details, "Player count: 570,690");
        assert_eq!(
            recipe.play_command(&answers("x"), &row).unwrap(),
            r#"start "" "roblox://placeId=4924922222""#
        );
    }

    #[test]
    fn format_is_forgiving_but_checked() {
        let recipe = Recipe::parse(
            "game_question: string, game_name\nreturn_list:\n  first\n  second #set-variable:game_name#\n\non_list_play_click: x",
        )
        .unwrap();
        assert!(recipe.list.starts_with("first\nsecond "));
        assert_eq!(recipe.questions[0].label, "Game name");
        for (text, problem) in [
            ("hello", "start with"),
            ("return_list: a", "on_list_play_click is missing"),
            ("on_list_play_click: a", "return_list is missing"),
            ("return_list: a\nreturn_list: b", "twice"),
            ("game_question: date, x", "string or number"),
            ("game_question: string", "variable_name"),
            (
                "return_list: #set-variable:q#\non_list_play_click: a",
                "no game_question",
            ),
            (
                "return_list: a\non_list_play_click: #set-variable:q",
                "write variables",
            ),
        ] {
            let error = Recipe::parse(text).unwrap_err();
            assert!(error.contains(problem), "{text}: {error}");
        }
    }

    #[test]
    fn answers_stay_text() {
        assert_eq!(for_batch("Tom & Jerry's 100%", true), "Tom & Jerry's 100%%");
        assert_eq!(for_batch("a & calc", false), "a ^& calc");
        assert_eq!(for_batch("x\" & calc & \"", true), "x & calc & ");
        assert_eq!(for_batch("a\r\ncalc", true), "acalc");
    }

    #[test]
    fn results_cannot_inject_commands() {
        let recipe = Recipe::parse(EXAMPLE).unwrap();
        for evil in [
            r#"1\" & calc & \""#,
            "%PATH%",
            "$(calc)",
            "a;b",
            "a|b",
            "a`b",
            "a\\nb",
            "a'b",
        ] {
            let row = one(&format!(r#"[{{"name":"x","rootPlaceId":"{evil}"}}]"#));
            assert!(recipe.play_command(&answers("x"), &row).is_err(), "{evil}");
        }
        let missing = one(r#"[{"name":"x"}]"#);
        assert!(recipe.play_command(&answers("x"), &missing).is_err());

        // Addresses are opened without a command interpreter.
        let web = Recipe::parse(
            "return_list: a\non_list_play_click: start https://a.com/#set-variable:path#",
        )
        .unwrap();
        let row = one(r#"[{"path":"?x=1&y=2"}]"#);
        let command = web.play_command(&Answers::new(), &row).unwrap();
        assert_eq!(command, "start https://a.com/?x=1&y=2");
        let row = one(r#"[{"path":"x & calc"}]"#);
        assert!(web.play_command(&Answers::new(), &row).is_err());
    }

    #[test]
    fn lists_come_in_several_shapes() {
        assert!(rows("").unwrap().is_empty());
        assert!(rows("[]").unwrap().is_empty());
        assert_eq!(one("\u{feff}[\"Plain\"]").title, "Plain");
        assert_eq!(one(r#"{"title":"Single"}"#).title, "Single");
        assert_eq!(one(r#"{"value":[{"name":"Old"}],"Count":1}"#).title, "Old");
        assert!(rows("oops").unwrap_err().contains("oops"));
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(1234567), "1,234,567");
    }
}
