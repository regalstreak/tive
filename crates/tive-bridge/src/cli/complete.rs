//! Completion for the five shells people use, made from the same table as the
//! help. Ids and names are completed by asking the bridge, which is quick.

use anyhow::ensure;

use super::help;
use super::out::Out;
use super::words::Words;
use crate::failure::{Code, Failure};

/// The shells that are written for.
const SHELLS: [&str; 5] = ["bash", "zsh", "fish", "powershell", "nu"];

pub fn run(mut words: Words, out: &Out) -> anyhow::Result<()> {
    let Some(shell) = words.0.first().cloned() else {
        return Err(Failure::new(Code::BadRequest, format!("say which shell: {}", SHELLS.join(", ")))
            .with_next("tive completion --install says how to put it in place")
            .into());
    };
    if shell == "--install" || shell == "install" {
        out.line(how_to_install());
        return Ok(());
    }
    if words.flag("--install") {
        out.line(how_to_install());
        return Ok(());
    }
    let shell = shell.to_lowercase();
    ensure!(SHELLS.contains(&&*shell), "there is no completion for “{shell}”: {}", SHELLS.join(", "));
    words.0.remove(0);
    words.nothing_left("completion")?;
    out.line(&script(&shell));
    Ok(())
}

/// What to type once, per shell.
fn how_to_install() -> String {
    "\
Put it where your shell looks, once:
  bash        tive completion bash > ~/.local/share/bash-completion/completions/tive
  zsh         tive completion zsh > \"${fpath[1]}/_tive\"
  fish        tive completion fish > ~/.config/fish/completions/tive.fish
  powershell  tive completion powershell | Out-String | Invoke-Expression
  nu          tive completion nu | save -f ~/.config/nushell/autoload/tive.nu

It reads the ids and names of this computer from the bridge as you type."
        .into()
}

fn script(shell: &str) -> String {
    let commands = {
        let mut tools = help::tools();
        tools.push("help");
        tools.join(" ")
    };
    match shell {
        "bash" => format!(
            r#"# tive completion, for bash. `tive completion bash > ~/.local/share/bash-completion/completions/tive`
_tive() {{
    local cur prev tool words at
    cur="${{COMP_WORDS[COMP_CWORD]}}"
    prev="${{COMP_WORDS[COMP_CWORD-1]}}"
    # What each takes that is not a word of its own.
    case "$prev" in
        --block|--beside|--terminal) at=blocks;;
        --tab|--seconds|--lines|--port) at=;;
        --format) COMPREPLY=($(compgen -W "text ansi html" -- "$cur")); return;;
        --for) COMPREPLY=($(compgen -W "done waiting idle text port" -- "$cur")); return;;
        --kind) COMPREPLY=($(compgen -W "chat terminal page view" -- "$cur")); return;;
        completion) COMPREPLY=($(compgen -W "bash zsh fish powershell nu --install" -- "$cur")); return;;
        *) at=;;
    esac
    if [ -n "$at" ]; then
        COMPREPLY=($(compgen -W "$(tive ids $at 2>/dev/null | cut -f1)" -- "$cur"))
        return
    fi
    tool="${{COMP_WORDS[1]}}"
    if [ "$COMP_CWORD" -le 1 ]; then
        COMPREPLY=($(compgen -W "{commands}" -- "$cur"))
        return
    fi
    case "$tool" in
        terminal|browser|plugin|api)
            # The action first, then an id of what it acts on.
            if [ "$COMP_CWORD" -eq 2 ]; then
                COMPREPLY=($(compgen -W "$(tive words "$tool")" -- "$cur"))
            else
                COMPREPLY=($(compgen -W "$(tive ids blocks 2>/dev/null | cut -f1)" -- "$cur"))
            fi;;
        *) COMPREPLY=($(compgen -W "$(tive words "$tool")" -- "$cur")) | true;;
    esac
}}
complete -o default -F _tive tive
"#
        ),
        "zsh" => {
            let described: String = help::COMMANDS
                .iter()
                .map(|command| format!("        '{}:{}'\n", command.tool, command.about.replace('\'', "")))
                .collect();
            format!(
                r#"#compdef tive
# tive completion, for zsh. `tive completion zsh > "${{fpath[1]}}/_tive"`
_tive() {{
    local -a commands
    commands=(
{described}    )
    if (( CURRENT == 2 )); then
        _describe -t commands 'tive' commands
        return
    fi
    case "$words[2]" in
        terminal|browser|plugin|api)
            if (( CURRENT == 3 )); then
                compadd -- ${{(z)=$(tive words "$words[2]")}}
            else
                compadd -- $(tive ids blocks 2>/dev/null | cut -f1)
            fi;;
        completion) compadd -- bash zsh fish powershell nu --install;;
        *) compadd -- ${{(z)=$(tive words "$words[2]")}};;
    esac
}}
_tive "$@"
"#
            )
        }
        "fish" => {
            let mut said = String::from(
                "# tive completion, for fish. `tive completion fish > ~/.config/fish/completions/tive.fish`\n",
            );
            for command in help::COMMANDS {
                said += &format!(
                    "complete -c tive -n '__fish_use_subcommand' -a '{}' -d '{}'\n",
                    command.tool,
                    command.about.replace('\'', "")
                );
                for action in command.actions {
                    said += &format!(
                        "complete -c tive -n '__fish_seen_subcommand_from {}' -a '{}'\n",
                        command.tool, action
                    );
                }
                for option in help::options(command.tool) {
                    let about = help::option_about(command.tool, &option);
                    said += &format!(
                        "complete -c tive -n '__fish_seen_subcommand_from {}' -l '{}' -d '{}'\n",
                        command.tool,
                        option.trim_start_matches("--"),
                        about.replace('\'', "")
                    );
                }
            }
            said += "complete -c tive -a '(tive ids blocks 2>/dev/null)'\n";
            said += "complete -c tive -n '__fish_seen_subcommand_from terminal browser' -a '(tive ids blocks 2>/dev/null)'\n";
            said
        }
        "powershell" => format!(
            r#"# tive completion, for PowerShell. `tive completion powershell | Out-String | Invoke-Expression`
Register-ArgumentCompleter -Native -CommandName tive -ScriptBlock {{
    param($wordToComplete, $commandAst, $cursorPosition)
    $words = $commandAst.CommandElements | ForEach-Object {{ $_.ToString() }}
    $tool = if ($words.Count -ge 2) {{ $words[1] }} else {{ '' }}
    $candidates = if ($words.Count -le 2) {{
        '{commands}' -split ' '
    }} elseif ($tool -in @('terminal', 'browser', 'plugin', 'api')) {{
        (& tive ids blocks 2>$null | ForEach-Object {{ ($_ -split "`t")[0] }})
    }} else {{
        (& tive words $tool 2>$null) -split ' '
    }}
    $candidates | Where-Object {{ $_ -like "$wordToComplete*" }} | ForEach-Object {{
        [System.Management.Automation.CompletionResult]::new($_, $_, 'ParameterValue', $_)
    }}
}}
"#
        ),
        _ => {
            let mut said = String::from(
                "# tive completion, for nu. `tive completion nu | save -f ~/.config/nushell/autoload/tive.nu`\n",
            );
            said += "export extern \"tive\" [\n    command?: string@'nu-complete tive words'\n    --block?: string@'nu-complete tive ids blocks'\n    ...rest: string\n]\n\n";
            said += "def 'nu-complete tive ids' [what: string] {\n    tive ids $what | lines | each {|line|\n        let parts = ($line | split row \"\\t\")\n        { value: $parts.0, description: ($parts.1? | default '') }\n    }\n}\n\n";
            said += "def 'nu-complete tive words' [] {\n    [\n";
            for command in help::COMMANDS {
                said += &format!(
                    "        {{ value: '{}', description: '{}' }}\n",
                    command.tool,
                    command.about.replace('\'', "")
                );
            }
            said += "    ]\n}\n";
            said
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_is_in_every_completion() {
        for shell in SHELLS {
            let said = script(shell);
            for tool in help::tools() {
                assert!(said.contains(tool), "{shell} does not complete {tool}");
            }
            assert!(said.contains("tive ids"), "{shell} does not ask for ids");
        }
        assert!(how_to_install().contains("fish") && how_to_install().contains("nu"));
    }
}
