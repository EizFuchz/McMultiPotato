//! Tells other computers in the network the server's name (multicast DNS, RFC 6762).
//!
//! When a player joins by IP address, the Minecraft client asks Windows for the name that belongs to
//! it, and then for the address that belongs to this name. If nobody knows, that takes 5 seconds.
//!
//! Many routers remember the names that devices announce, and then answer such questions at once.
//! Other computers also ask the whole network, and get their answer from the server itself.

use core::{fmt::Write as _, net::Ipv4Addr};

use crate::bytes::{Put, Reader, Text, Writer};

/// Where questions and answers are sent, as UDP packets.
pub const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
pub const PORT: u16 = 5353;
/// Enough for everything the server sends.
pub const MAX_PACKET: usize = 140;

const ADDRESS: u16 = 1;
const NAME: u16 = 12;
const NEW_ADDRESS: u16 = 28;
const NOTHING_ELSE: u16 = 47;

const INTERNET: u16 = 1;
/// Set in the class of an answer if nobody else can have a different one, and in the class of a
/// question for something that does not matter here.
const CLASS_FLAG: u16 = 0x8000;
/// How long others may remember an answer, in seconds.
const LIFETIME: i32 = 120;

/// The server's name. Several servers in one network need different ones.
fn own_name(address: Ipv4Addr) -> Text<21> {
    let mut name = Text::new();
    // Always fits.
    let _ = write!(name, "multipotato-{}.local", address.octets()[3]);
    name
}

/// An address as it is asked for: a name with the numbers in reverse.
fn reverse_name(address: Ipv4Addr) -> Text<28> {
    let mut name = Text::new();
    let [a, b, c, d] = address.octets();
    // Always fits.
    let _ = write!(name, "{d}.{c}.{b}.{a}.in-addr.arpa");
    name
}

/// Writes a packet that tells the server's name and address to everyone. It should be sent twice
/// after the server got its address, one second apart.
pub fn announcement(address: Ipv4Addr, out: &mut Writer) {
    head(out, 2);
    record(out, address, ADDRESS);
    record(out, address, NAME);
}

/// Writes the answer to a packet, if it contains a question about this server.
pub fn answer(packet: &[u8], address: Ipv4Addr, out: &mut Writer) -> Option<()> {
    let (own, reverse) = (own_name(address), reverse_name(address));
    let mut packet = Reader(packet);
    let (_id, flags, questions) = (packet.u16()?, packet.u16()?, packet.u16()?);
    // The highest bit marks answers, and the next four are 0 for simple questions.
    if flags & 0xF800 != 0 {
        return None;
    }
    packet.take(6)?; // other counts
    for _ in 0..questions {
        let name_len = packet.0.iter().position(|&byte| byte == 0)? + 1;
        let name = packet.take(name_len)?;
        let (kind, class) = (packet.u16()?, packet.u16()?);
        let lowercase = || name.iter().map(u8::to_ascii_lowercase);
        let kind = match kind {
            _ if class & !CLASS_FLAG != INTERNET => continue,
            ADDRESS if encoded(&own).eq(lowercase()) => ADDRESS,
            // Says that there is no such address.
            NEW_ADDRESS if encoded(&own).eq(lowercase()) => NOTHING_ELSE,
            NAME if encoded(&reverse).eq(lowercase()) => NAME,
            _ => continue,
        };
        head(out, 1);
        record(out, address, kind);
        return Some(());
    }
    None
}

/// Writes the start of a packet from the owner of a name.
fn head(out: &mut Writer, answers: u16) {
    for number in [0, 0x8400, 0, answers, 0, 0] {
        out.u16(number);
    }
}

/// Writes one of the server's facts.
fn record(out: &mut Writer, address: Ipv4Addr, kind: u16) {
    let own = own_name(address);
    if kind == NAME {
        put_name(out, &reverse_name(address));
    } else {
        put_name(out, &own);
    }
    out.u16(kind);
    out.u16(INTERNET | CLASS_FLAG);
    out.i32(LIFETIME);
    let name_len = encoded(&own).count() as u16;
    match kind {
        ADDRESS => {
            out.u16(4);
            out.put(&address.octets());
        }
        NAME => {
            out.u16(name_len);
            put_name(out, &own);
        }
        _ => {
            // Which kinds exist for this name, as the first byte of a set of bits.
            let kinds = [0, 1, 0x80 >> ADDRESS];
            out.u16(name_len + kinds.len() as u16);
            put_name(out, &own);
            out.put(&kinds);
        }
    }
}

fn put_name<const N: usize>(out: &mut Writer, name: &Text<N>) {
    encoded(name).for_each(|byte| out.u8(byte));
}

/// A name as it is sent: every part comes after its length, and a zero ends it.
fn encoded<const N: usize>(name: &Text<N>) -> impl Iterator<Item = u8> {
    let parts = name.text().split('.').flat_map(|part| {
        let len = part.len() as u8;
        core::iter::once(len).chain(part.bytes())
    });
    parts.chain([0])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    const OWN_ADDRESS: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 34);
    const OWN_NAME: &[u8] = b"\x0Emultipotato-34\x05local\0";
    const REVERSE: &[u8] = b"\x0234\x010\x010\x0210\x07in-addr\x04arpa\0";

    fn question(name: &[u8], kind: u8) -> Vec<u8> {
        [name, &[0, kind, 0, 1]].concat()
    }

    fn packet(questions: &[&[u8]]) -> Vec<u8> {
        let count = questions.len() as u8;
        let head = [0, 0, 0, 0, 0, count, 0, 0, 0, 0, 0, 0];
        [&head, &questions.concat()[..]].concat()
    }

    fn ask(packet: &[u8]) -> Option<Vec<u8>> {
        let mut buffer = [0; MAX_PACKET];
        let mut out = Writer::new(&mut buffer);
        answer(packet, OWN_ADDRESS, &mut out)?;
        assert!(!out.overflowed());
        Some(out.written().to_vec())
    }

    /// The answer to one question, without what is always the same.
    fn result(name: &[u8], kind: u8) -> Vec<u8> {
        let answer = ask(&packet(&[&question(name, kind)])).unwrap();
        let rest = answer.strip_prefix(b"\0\0\x84\0\0\0\0\x01\0\0\0\0");
        rest.and_then(|r| r.strip_prefix(name)).unwrap().to_vec()
    }

    #[test]
    fn tells_its_name() {
        let expected = [b"\0\x0C\x80\x01\0\0\0\x78\0\x16", OWN_NAME].concat();
        assert_eq!(result(REVERSE, 12), expected);
    }

    #[test]
    fn tells_its_address() {
        let expected = b"\0\x01\x80\x01\0\0\0\x78\0\x04\x0A\0\0\x22";
        assert_eq!(result(OWN_NAME, 1), expected);
        let ask_for = |name| ask(&packet(&[&question(name, 1)]));
        assert_eq!(ask_for(b"\x0EMultiPotato-34\x05LOCAL\0"), ask_for(OWN_NAME));
    }

    #[test]
    fn has_no_address_of_the_newer_kind() {
        let expected = [b"\0\x2F\x80\x01\0\0\0\x78\0\x19", OWN_NAME, b"\0\x01\x40"].concat();
        assert_eq!(result(OWN_NAME, 28), expected);
    }

    #[test]
    fn announces_both() {
        let mut buffer = [0; MAX_PACKET];
        let mut out = Writer::new(&mut buffer);
        announcement(OWN_ADDRESS, &mut out);
        assert!(!out.overflowed());
        let rest = out.written().strip_prefix(b"\0\0\x84\0\0\0\0\x02\0\0\0\0");
        let address = [OWN_NAME, &result(OWN_NAME, 1)].concat();
        let name = [REVERSE, &result(REVERSE, 12)].concat();
        assert_eq!(rest.unwrap(), [address, name].concat());
    }

    #[test]
    fn finds_its_question_among_others() {
        let other = question(b"\x07printer\x05local\0", 1);
        let own = question(OWN_NAME, 1);
        let answer = ask(&packet(&[&own]));
        assert!(answer.is_some());
        assert_eq!(ask(&packet(&[&other, &own, &other])), answer);
        assert_eq!(ask(&packet(&[&other, &other])), None);
    }

    #[test]
    fn everything_else_is_ignored() {
        let good = packet(&[&question(OWN_NAME, 1)]);
        assert!(ask(&good).is_some());
        for len in 0..good.len() {
            assert_eq!(ask(&good[..len]), None);
        }
        // answers, other requests, no question, and other classes
        for (at, value) in [(2, 0x80), (2, 0x28), (5, 0), (good.len() - 1, 2)] {
            let mut packet = good.clone();
            packet[at] = value;
            assert_eq!(ask(&packet), None);
        }
        for (name, kind) in [
            (OWN_NAME, 12),
            (REVERSE, 1),
            (b"\0", 1),
            (b"\x0Emultipotato-35\x05local\0", 1),
            (b"\x0Emultipotato-34\0", 1),
            (b"\x0235\x010\x010\x0210\x07in-addr\x04arpa\0", 12),
        ] {
            assert_eq!(ask(&packet(&[&question(name, kind)])), None);
        }
    }

    #[test]
    fn longest_names_fit() {
        let address = Ipv4Addr::new(255, 254, 253, 252);
        let name = b"\x0Fmultipotato-252\x05local\0";
        let reverse = b"\x03252\x03253\x03254\x03255\x07in-addr\x04arpa\0";
        for question in [question(reverse, 12), question(name, 28)] {
            let mut buffer = [0; MAX_PACKET];
            let mut out = Writer::new(&mut buffer);
            answer(&packet(&[&question]), address, &mut out).unwrap();
            assert!(!out.overflowed());
            assert!(out.written().windows(name.len()).any(|part| part == name));
        }
        let mut buffer = [0; MAX_PACKET];
        let mut out = Writer::new(&mut buffer);
        announcement(address, &mut out);
        assert!(!out.overflowed());
    }
}
