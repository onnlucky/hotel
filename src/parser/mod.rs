// The parsers of the Rust VM, generated from the grammars of tools/parser/ by tlmeta.tl with
// rustabstract.tl; `make parsers` regenerates them.

pub mod hotel;
pub mod json;
pub mod meta;
pub mod xml;

use crate::args::Args;
use crate::heap::Gc;
use crate::value::Value;
use crate::vm::{Flow, Vm};

/// the parse tree of hotel code, as the compiler takes it; the error as "parse error: <expected> at: <line>:<char>"
pub fn parse_hotel(code: &str) -> Result<Value, String> {
    let mut p = meta::Parser::new(code);
    if p.parse(hotel::parse_start) {
        return Ok(std::mem::replace(&mut p.value, Value::Null));
    }
    Err(format!("parse error: {} at: {}:{}", p.error_msg.as_deref().unwrap_or("(null)"), p.error_line, p.error_char))
}

/// the value of a JSON text (a bit more lenient than JSON: see tools/parser/json.tlg)
pub fn parse_json(text: &str) -> Result<Value, String> {
    let mut p = meta::Parser::new(text);
    p.most_stack = meta::MAX_STACK_JSON;
    if p.parse(json::parse_start) {
        return Ok(std::mem::replace(&mut p.value, Value::Null));
    }
    Err(format!("parse error: {} at: {}:{}", p.error_msg.as_deref().unwrap_or("(null)"), p.error_line, p.error_char))
}

/// _json_parse(text)
pub fn json_parse(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Str(text)) = args.get(0) else { return vm.fail("expected a String") };
    if let Some(v) = crate::natives::json::read(text.as_str()) {
        return v.into();
    }
    match parse_json(text.as_str()) {
        Ok(v) => v.into(),
        Err(e) => vm.fail(e),
    }
}

/// the value of an XML/HTML text as a stream of tokens (see tools/parser/xml.tlg)
pub fn parse_xml(text: &str) -> Result<Value, String> {
    let mut p = meta::Parser::new(text);
    if p.parse(xml::parse_start) {
        return Ok(std::mem::replace(&mut p.value, Value::Null));
    }
    Err(format!("parse error: {} at: {}:{}", p.error_msg.as_deref().unwrap_or("(null)"), p.error_line, p.error_char))
}

/// _xml_parse(text)
pub fn xml_parse(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Str(text)) = args.get(0) else { return vm.fail("expected a String") };
    match parse_xml(text.as_str()) {
        Ok(v) => v.into(),
        Err(e) => vm.fail(e),
    }
}

/// parse(code): the global the compiler calls
pub fn parse(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Str(code)) = args.get(0) else { return vm.fail("expected a String") };
    match parse_hotel(code.as_str()) {
        Ok(v) => v.into(),
        Err(e) => vm.fail(e),
    }
}
