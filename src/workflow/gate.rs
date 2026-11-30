/// Added lint-bypass lines in JS/TS sources and any change to an ESLint config.
pub fn lint_bypass_violations(diff: &str) -> Vec<String> {
    const BAD: [&str; 3] = ["eslint-disable", "@ts-ignore", "@ts-nocheck"];
    const JS_TS: [&str; 8] = [".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs", ".mts", ".cts"];

    let mut out = Vec::new();
    let mut current: Option<String> = None;
    for line in diff.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            current = None;
            if let Some((_, path)) = rest.rsplit_once(" b/") {
                let path = path.trim();
                if is_eslint_config(path) {
                    out.push(format!("{path}: ESLint config changed"));
                }
            }
        }
        if let Some(rest) = line.strip_prefix("+++ ") {
            current = rest.strip_prefix("b/").map(str::to_string);
        }
        if line.starts_with('+')
            && !line.starts_with("+++")
            && let Some(path) = &current
            && JS_TS.iter().any(|ext| path.ends_with(ext))
            && BAD.iter().any(|token| line.contains(token))
        {
            let text: String = line[1..].trim().chars().take(200).collect();
            out.push(format!("{path}: {text}"));
        }
    }
    out
}

fn is_eslint_config(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    (name.starts_with("eslint.config.") && name.len() > "eslint.config.".len())
        || name.starts_with(".eslintrc")
}
