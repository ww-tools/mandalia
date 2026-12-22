//! The words after a command. No message repeats a word that was not understood: it may be a
//! secret typed in the wrong place.

pub(crate) struct Args {
    pub list: Vec<String>,
}

impl Args {
    pub(crate) fn new(list: Vec<String>) -> Args {
        Args { list }
    }

    /// Removes a flag and says whether it was there.
    pub(crate) fn flag(&mut self, name: &str) -> bool {
        let before = self.list.len();
        self.list.retain(|arg| arg != name);
        self.list.len() != before
    }

    /// Removes an option and its value.
    pub(crate) fn option(&mut self, name: &str) -> Result<Option<String>, String> {
        match self.list.iter().position(|arg| arg == name) {
            None => Ok(None),
            Some(index) if index + 1 < self.list.len() => {
                let value = self.list.remove(index + 1);
                self.list.remove(index);
                Ok(Some(value))
            }
            Some(_) => Err(format!("{name} needs a value")),
        }
    }

    pub(crate) fn done(&self) -> Result<(), String> {
        if self.list.is_empty() {
            Ok(())
        } else {
            Err("there is a word here that is not understood. Try: mandalia help".to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_not_understood_is_not_repeated() {
        let args = Args::new(vec!["canary-value-123".to_string()]);
        let message = args.done().unwrap_err();
        assert!(!message.contains("canary"), "{message}");
    }
}
