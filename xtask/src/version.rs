use anyhow::{Result, bail};

fn parse(tag: &str) -> Result<Option<[u16; 3]>> {
    let Some(core) = tag.strip_prefix('v').and_then(|s| s.strip_suffix("-beta")) else {
        return Ok(None);
    };
    let parts: Vec<_> = core.split('.').collect();
    if parts.len() != 3
        || parts.iter().any(|part| {
            part.is_empty()
                || (part.len() > 1 && part.starts_with('0'))
                || !part.bytes().all(|b| b.is_ascii_digit())
        })
    {
        return Ok(None);
    }
    let mut result = [0; 3];
    for (index, part) in parts.iter().enumerate() {
        result[index] = part
            .parse()
            .map_err(|_| anyhow::anyhow!("Beta tag component exceeds 65535: {tag}"))?;
    }
    Ok(Some(result))
}

pub fn next_beta<'a>(tags: impl Iterator<Item = &'a str>) -> Result<String> {
    let mut latest = None;
    for tag in tags {
        if let Some(version) = parse(tag)? {
            latest = Some(latest.map_or(version, |old: [u16; 3]| old.max(version)));
        }
    }
    let initial = [0, 1, 0];
    let next = match latest {
        None => initial,
        Some(current) if current < initial => initial,
        Some([major, minor, patch]) => {
            let Some(patch) = patch.checked_add(1) else {
                bail!("Patch version reached 65535");
            };
            [major, minor, patch]
        }
    };
    Ok(format!("{}.{}.{}-beta", next[0], next[1], next[2]))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn increments_latest_beta_and_ignores_other_tags() {
        for (tags, expected) in [
            (vec![], "0.1.0-beta"),
            (vec!["v0.0.9-beta"], "0.1.0-beta"),
            (vec!["v0.1.0-beta"], "0.1.1-beta"),
            (
                vec!["v0.2.9-beta", "v0.2.10-beta", "v0.1.99-beta"],
                "0.2.11-beta",
            ),
            (
                vec![
                    "v0.1.0",
                    "v1.0.0-rc",
                    "v0.1.999-beta.1",
                    "release-v9.0.0-beta",
                ],
                "0.1.0-beta",
            ),
            (vec!["v0.2.9-beta", "v1.0.0-beta"], "1.0.1-beta"),
        ] {
            assert_eq!(next_beta(tags.into_iter()).unwrap(), expected);
        }
        assert!(next_beta(["v0.1.65535-beta"].into_iter()).is_err());
        assert!(next_beta(["v0.1.65536-beta"].into_iter()).is_err());
    }
}
