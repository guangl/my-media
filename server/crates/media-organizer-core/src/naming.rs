//! Non-recursive template expansion. Validate the rendered component before joining a path.
type Result<T> = std::result::Result<T, &'static str>;

pub fn component(value: &str) -> Result<&str> {
    if value.trim().is_empty()
        || value.starts_with('.')
        || value.contains(['/', '\\'])
        || value.chars().any(char::is_control)
        || value.len() > 255
    {
        return Err("文件名或模板无效");
    }
    Ok(value)
}
pub fn validate_template(naming: &str) -> Result<()> {
    let length = naming.len();
    let flat = naming.starts_with("{flat}");
    if flat && naming.contains('/') {
        return Err("平铺命名不能包含目录");
    }
    let naming = naming.strip_prefix("{flat}").unwrap_or(naming);
    if length > 200 || !naming.contains("{title}") || naming.split('/').count() > 6 {
        return Err("命名规则需包含 {title}，最多六层、200 字节");
    }
    for part in naming.split('/') {
        component(part.trim())?;
        expand(part, |_| "x")?;
    }
    Ok(())
}

// Do not expand braces or path separators contributed by metadata.
pub fn expand<'a>(mut part: &str, value: impl Fn(&str) -> &'a str) -> Result<String> {
    let mut out = String::new();
    while let Some((literal, rest)) = part.split_once('{') {
        let Some((key, tail)) = rest.split_once('}') else {
            return Err("命名字段缺少右括号");
        };
        if literal.contains('}')
            || !matches!(
                key,
                "title" | "year" | "season" | "episode" | "quality" | "group" | "tags" | "clean"
            )
        {
            return Err("未知命名字段");
        }
        out.push_str(literal);
        out.push_str(value(key));
        part = tail;
    }
    if part.contains('}') {
        return Err("命名字段缺少左括号");
    }
    out.push_str(part);
    Ok(out)
}
