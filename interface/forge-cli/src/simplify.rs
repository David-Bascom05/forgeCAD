//! `forgecad simplify` and the MCP tool: the words in, the shared workflow
//! (`forge_lang::simplify::doc`) does the rest.
use forge_agent::json::Json;
use forge_lang::simplify::doc::operation;
use std::path::Path;

pub fn run(argv: &[String]) -> std::process::ExitCode {
    super::said(operation(argv, None), argv.iter().any(|a| a == "--json"))
}

pub(crate) fn rpc(root: &Path, writable: bool, params: &Json) -> Result<(Json, String), String> {
    let action = params
        .get("action")
        .and_then(Json::str)
        .ok_or("Simplify needs an action")?;
    if !writable && action != "preview" {
        return Err("Only preview is available in a read-only session".into());
    }
    let file = params
        .get("file")
        .and_then(Json::str)
        .ok_or("Simplify needs a file")?;
    let root_path = |name: &str| {
        root.join(name)
            .to_str()
            .map(str::to_owned)
            .ok_or("Path is not UTF-8")
    };
    let mut words = vec![action.into(), root_path(file)?];
    if let Some(options) = params.get("rules") {
        let Json::Arr(options) = options else {
            return Err("rules must be an array of option strings".into());
        };
        for option in options {
            let word = option.str().ok_or("rules must contain option strings")?;
            if word == "-o" {
                return Err("Supply the output as the out parameter".into());
            }
            words.push(word.into());
        }
    }
    if let Some(out) = params.get("out").and_then(Json::str) {
        words.extend(["-o".into(), root_path(out)?]);
    }
    operation(&words, Some(root))
}
