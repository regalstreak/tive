//! What went wrong between an agent and its model, for people.

use serde_json::{Value, json};

/// A title, what can be done about it, and what the agent said.
pub fn explain(error: &str) -> Value {
    let said = error.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = said.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| lower.contains(word));
    let (title, advice) = match () {
        () if has(&["oauth", "401", "unauthorized", "authentication", "api key", "not signed in", "invalid_grant"]) => {
            ("The agent is signed out", "Sign in again in a terminal, then continue.")
        }
        () if has(&["429", "rate limit", "rate_limit", "quota", "usage limit", "overloaded", "529"]) => {
            ("The model is busy or your limit is used up", "Wait a little, or choose another model.")
        }
        () if has(&["413", "too large", "too long", "context length", "context_length", "maximum context"]) => {
            ("This chat got too long for the model", "Compact it with /compact, then continue.")
        }
        () if has(&["enotfound", "getaddrinfo", "dns", "offline", "enetunreach", "ehostunreach"]) => {
            ("No internet connection", "The computer cannot reach the model. Check its connection, then continue.")
        }
        () if has(&[
            "connection",
            "network",
            "fetch failed",
            "socket",
            "terminated",
            "timed out",
            "timeout",
            "econn",
            "502",
            "503",
            "504",
        ]) =>
        {
            ("The connection to the model broke off", "What was done so far is kept.")
        }
        () => ("The model answered with an error", "What was done so far is kept."),
    };
    let detail: String = said.chars().take(300).collect();
    json!({"title": title, "advice": advice, "detail": detail})
}

#[cfg(test)]
mod tests {
    use super::explain;

    #[test]
    fn errors_say_what_to_do() {
        let title = |error: &str| explain(error)["title"].as_str().unwrap().to_owned();
        assert_eq!(title("Connection error."), "The connection to the model broke off");
        assert_eq!(title("Connection error.: getaddrinfo ENOTFOUND api.anthropic.com"), "No internet connection");
        assert_eq!(title("429 {\"type\":\"error\"}"), "The model is busy or your limit is used up");
        assert_eq!(
            title("OAuth refresh failed for anthropic: token refresh request failed"),
            "The agent is signed out"
        );
        assert_eq!(title("boom"), "The model answered with an error");
    }
}
