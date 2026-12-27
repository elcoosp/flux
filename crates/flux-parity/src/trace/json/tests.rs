//! JSON parser unit tests, moved verbatim from the monolith (FLUX-088).

use super::*;

#[test]
fn parses_scalars() {
    assert_eq!(Json::parse("null").unwrap(), Json::Null);
    assert_eq!(Json::parse("true").unwrap(), Json::Bool(true));
    assert_eq!(Json::parse("42").unwrap(), Json::Num("42".into()));
    assert_eq!(Json::parse("\"hi\"").unwrap(), Json::Str("hi".into()));
}

#[test]
fn sorts_object_keys() {
    let v = Json::parse(r#"{"b":1,"a":2}"#).unwrap();
    assert_eq!(v.canonical(), r#"{"a":2,"b":1}"#);
}

#[test]
fn drops_span_key() {
    let v = Json::parse(r#"{"event":"x","span":"flux://m#L1","n":"n1"}"#).unwrap();
    assert_eq!(v.canonical(), r#"{"event":"x","n":"n1"}"#);
}

#[test]
fn rejects_garbage() {
    assert!(Json::parse("{not json}").is_err());
    assert!(Json::parse("{\"a\":}").is_err());
}
