//! Nintendo 64-specific configuration.

/// Configuration options for Nintendo 64 emulation.
#[derive(Debug, Clone)]
pub struct N64Config {
    /// Whether the two halves of a picture a game draws in two fields are joined into one steady
    /// picture (`n64-join-halves`, nr-w1pc), or each is shown alone as it comes.
    pub join_halves: bool,
}

impl Default for N64Config {
    fn default() -> Self {
        Self { join_halves: true }
    }
}

impl N64Config {
    // A `match` although there is one key: `example_tests` reads the documented keys from the arms
    // of `match key`, as it does for every other parser.
    #[allow(clippy::single_match)]
    pub(crate) fn apply_config_value(&mut self, key: &str, value: &str) -> Result<(), String> {
        let key = key.replace('-', "_");
        match key.as_str() {
            "n64_join_halves" => {
                self.join_halves = crate::platform::config::parse_bool(value).map_err(|_| {
                    format!(
                        "Invalid n64_join_halves value: '{value}'. Valid options are: true, false"
                    )
                })?;
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::platform::config::Config;

    #[test]
    fn n64_join_halves_is_read_from_the_settings_file() {
        let mut config = Config::default();
        assert!(config.n64.join_halves, "joined by default");
        config
            .apply_config_value("n64-join-halves", "false")
            .unwrap();
        assert!(!config.n64.join_halves);
        config
            .apply_config_value("n64-join-halves", "true")
            .unwrap();
        assert!(config.n64.join_halves);
        assert!(
            config
                .apply_config_value("n64-join-halves", "maybe")
                .is_err()
        );
    }
}
