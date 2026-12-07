//! Comparison of normalized PEP 440 versions, the form uv writes.

use ::std::cmp::Ordering;

/// The parts of a normalized PEP 440 version, each empty if absent:
/// `[N!]N(.N)*[{a|b|rc}N][.postN][.devN][+local]`.
struct Version<'a> {
    epoch: &'a str,
    release: &'a str,
    pre_kind: &'a str,
    pre: &'a str,
    post: &'a str,
    dev: &'a str,
    local: &'a str,
}

fn digits_prefix(s: &str) -> usize {
    s.bytes().take_while(u8::is_ascii_digit).count()
}

/// Strips `prefix` followed by at least one digit from s, returning the digits
/// and the rest.
fn strip_numbered<'a>(s: &'a str, prefix: &str) -> Option<(&'a str, &'a str)> {
    let rest = s.strip_prefix(prefix)?;
    let n = digits_prefix(rest);
    (n > 0).then(|| rest.split_at(n))
}

fn parse(s: &str) -> Option<Version<'_>> {
    let (main, local) = s.split_once('+').unwrap_or((s, ""));
    if s.contains('+')
        && !local.split('.').all(|seg| {
            !seg.is_empty()
                && seg
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        })
    {
        return None;
    }
    let (epoch, rest) = match main.split_once('!') {
        Some((epoch, rest)) if is_numeric(epoch) => (epoch, rest),
        Some(_) => return None,
        None => ("", main),
    };

    let mut end = digits_prefix(rest);
    if end == 0 {
        return None;
    }
    while rest[end..].starts_with('.') && digits_prefix(&rest[end + 1..]) > 0 {
        end += 1 + digits_prefix(&rest[end + 1..]);
    }
    let (release, mut rest) = rest.split_at(end);

    let (mut pre_kind, mut pre) = ("", "");
    for kind in ["a", "b", "rc"] {
        if let Some((n, r)) = strip_numbered(rest, kind) {
            (pre_kind, pre, rest) = (kind, n, r);
            break;
        }
    }
    let mut post = "";
    if let Some((n, r)) = strip_numbered(rest, ".post") {
        (post, rest) = (n, r);
    }
    let mut dev = "";
    if let Some((n, r)) = strip_numbered(rest, ".dev") {
        (dev, rest) = (n, r);
    }
    if !rest.is_empty() {
        return None;
    }
    Some(Version {
        epoch,
        release,
        pre_kind,
        pre,
        post,
        dev,
        local,
    })
}

pub fn is_numeric(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())
}

/// Compares decimal numbers of any length, an empty one being 0.
pub fn compare_numbers(a: &str, b: &str) -> Ordering {
    let a = a.trim_start_matches('0');
    let b = b.trim_start_matches('0');
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

/// Compares normalized PEP 440 versions, or returns None if either is not
/// one.
pub fn compare_versions(a: &str, b: &str) -> Option<Ordering> {
    let (va, vb) = (parse(a)?, parse(b)?);
    Some(compare(&va, &vb))
}

fn compare(a: &Version, b: &Version) -> Ordering {
    let mut order = compare_numbers(a.epoch, b.epoch);

    // Trailing zeros do not count, 1.0 is 1.0.0.
    let ra: Vec<&str> = a.release.split('.').collect();
    let rb: Vec<&str> = b.release.split('.').collect();
    for i in 0..ra.len().max(rb.len()) {
        let x = ra.get(i).copied().unwrap_or("0");
        let y = rb.get(i).copied().unwrap_or("0");
        order = order.then_with(|| compare_numbers(x, y));
    }

    // A dev release without a pre or post release sorts before every pre
    // release, and a final release sorts after them.
    let pre_rank = |v: &Version| match v.pre_kind {
        "" if v.post.is_empty() && !v.dev.is_empty() => -1,
        "" => 3,
        "a" => 0,
        "b" => 1,
        _ => 2,
    };
    order
        .then_with(|| pre_rank(a).cmp(&pre_rank(b)))
        .then_with(|| compare_numbers(a.pre, b.pre))
        // No post release sorts before any post release.
        .then_with(|| (!a.post.is_empty()).cmp(&!b.post.is_empty()))
        .then_with(|| compare_numbers(a.post, b.post))
        // No dev release sorts after any dev release.
        .then_with(|| a.dev.is_empty().cmp(&b.dev.is_empty()))
        .then_with(|| compare_numbers(a.dev, b.dev))
        .then_with(|| compare_local(a.local, b.local))
}

/// Compares local versions. No local version sorts before any local version,
/// and numeric segments sort after alphanumeric ones.
fn compare_local(a: &str, b: &str) -> Ordering {
    if a.is_empty() || b.is_empty() {
        return a.len().cmp(&b.len());
    }
    let la: Vec<&str> = a.split('.').collect();
    let lb: Vec<&str> = b.split('.').collect();
    for (x, y) in la.iter().zip(&lb) {
        let order = match (is_numeric(x), is_numeric(y)) {
            (true, true) => compare_numbers(x, y),
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            (false, false) => x.cmp(y),
        };
        if order.is_ne() {
            return order;
        }
    }
    la.len().cmp(&lb.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compare_versions() {
        use Ordering::*;
        for (a, b, want) in [
            ("1.2.3", "1.10.0", Some(Less)),
            ("1.0", "1.0.0", Some(Equal)),
            ("1.0.dev1", "1.0a1", Some(Less)),
            ("1.0a1", "1.0b1", Some(Less)),
            ("1.0rc1", "1.0", Some(Less)),
            ("1.0", "1.0.post1", Some(Less)),
            ("1.0.post1.dev1", "1.0.post1", Some(Less)),
            ("1.0a1.dev1", "1.0a1", Some(Less)),
            ("1!1.0", "2.0", Some(Greater)),
            ("1.0", "1.0+local", Some(Less)),
            ("1.0+abc", "1.0+1", Some(Less)),
            ("2025.4.26", "2025.1.31", Some(Greater)),
            ("1.0", "latest", None),
            ("1.0a", "1.0", None),
            ("1.0+", "1.0", None),
        ] {
            assert_eq!(
                compare_versions(a, b),
                want,
                "compare_versions({a:?}, {b:?})"
            );
        }
    }
}
