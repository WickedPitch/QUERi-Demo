//! The read capability is a closed catalog. No command accepts an OS path.
const SHELF: [(&str, &str); 2] = [
    ("notice.md", include_str!("../workspace/notice.md")),
    ("response.txt", include_str!("../workspace/response.txt")),
];

#[derive(Clone, Copy)]
pub struct Passage {
    document: &'static str,
    line: usize,
    text: &'static str,
}

impl Passage {
    pub fn citation(self) -> String {
        format!("{}:{}", self.document, self.line)
    }

    pub fn render(self) -> String {
        format!("[{}] {}", self.citation(), self.text)
    }
}

#[derive(Default)]
pub struct Shelf {
    pub allowed: bool,
}

impl Shelf {
    fn authorize(&self) -> Result<(), &'static str> {
        self.allowed
            .then_some(())
            .ok_or("Document access is off. Use /allow docs for this session.")
    }

    pub fn resolve(&self, reference: &str) -> Result<Passage, &'static str> {
        self.authorize()?;
        let (name, number) = reference.rsplit_once(':').ok_or("Use document:line.")?;
        let line: usize = number.parse().map_err(|_| "Invalid line.")?;
        let (document, body) = SHELF
            .iter()
            .find(|(id, _)| *id == name)
            .ok_or("Document outside catalog.")?;
        let text = line
            .checked_sub(1)
            .and_then(|i| body.lines().nth(i))
            .ok_or("Line outside document.")?;
        Ok(Passage {
            document,
            line,
            text,
        })
    }

    /// Two explicit rehearsal exercises. Re-resolve sources under the current grant.
    pub fn compare(&self, query: &str) -> Result<String, &'static str> {
        let hits = self.search(query)?;
        let has = |phrase: &str| hits.iter().any(|h| h.text.contains(phrase));
        let mut findings = Vec::new();
        if has("was scheduled for") && has("took place on") {
            findings.push(
                "The notice gives a scheduled date. The performer reports a different actual date.",
            );
        }
        if has("badge was delivered") && has("badge was not delivered") {
            findings.push("The accounts disagree on badge delivery. Delivery remains unresolved.");
        }
        if findings.is_empty() {
            return Ok("No supported comparison for these passages.".into());
        }
        let evidence = hits
            .into_iter()
            .map(|p| p.render())
            .collect::<Vec<_>>()
            .join("\n");
        Ok(format!("{}\n{}", findings.join("\n"), evidence))
    }

    pub fn search(&self, query: &str) -> Result<Vec<Passage>, &'static str> {
        self.authorize()?;
        let terms: Vec<_> = query
            .split(|c: char| !c.is_alphanumeric())
            .filter(|s| s.len() >= 3)
            .map(str::to_lowercase)
            .filter(|s| {
                !matches!(
                    s.as_str(),
                    "the"
                        | "was"
                        | "when"
                        | "what"
                        | "did"
                        | "for"
                        | "are"
                        | "about"
                        | "that"
                        | "and"
                        | "find"
                        | "please"
                        | "where"
                        | "how"
                        | "does"
                        | "say"
                )
            })
            .collect();
        let mut hits = Vec::new();
        for (name, body) in SHELF {
            for (i, text) in body
                .lines()
                .enumerate()
                .filter(|(_, t)| !t.starts_with('#'))
            {
                let lower = text.to_lowercase();
                if terms
                    .iter()
                    .any(|t| lower.split(|c: char| !c.is_alphanumeric()).any(|w| w == t))
                {
                    let hit = self.resolve(&format!("{name}:{}", i + 1))?;
                    if text != hit.text {
                        return Err("Source verification failed.");
                    }
                    hits.push(hit);
                }
            }
        }
        Ok(hits)
    }
}
