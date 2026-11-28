use std::io::{self, Write};
use std::time::Duration;

pub enum Backend {
    Stub(String),
    #[cfg(feature = "live")]
    Live(crate::live::Dispatch),
}

pub fn display(text: &str) -> String {
    text.chars()
        .filter(|c| {
            *c == '\n'
                || !c.is_control()
                    && !matches!(*c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .collect()
}

impl Backend {
    pub async fn stream(&self) -> Result<String, &'static str> {
        let emit = |piece: &str| {
            print!("{}", display(piece));
            let _ = io::stdout().flush();
        };
        match self {
            Self::Stub(text) => {
                for piece in text.split_inclusive(char::is_whitespace) {
                    emit(piece);
                    tokio::time::sleep(Duration::from_millis(15)).await;
                }
                Ok(text.clone())
            }
            #[cfg(feature = "live")]
            Self::Live(dispatch) => dispatch.generate(emit).await,
        }
    }
}
