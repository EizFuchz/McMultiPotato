//! Creepers that burst into confetti, for players who like creepers better than holes.
//!
//! The original has no such thing. To clients, it is a firework rocket that goes off right away.

use crate::{
    bytes::{Put, Writer},
    edits::Flash,
    game::Game,
    generated::ids::{
        item::FIREWORK_ROCKET,
        packet::play::clientbound::{REMOVE_ENTITIES, SET_ENTITY_DATA},
        registry::{COMPONENT_FIREWORKS, ENTITY_FIREWORK_ROCKET},
    },
    others::describe_entity,
};

/// The colours of the original's dyes in fireworks: red, green, and blue in the last three bytes.
const COLOURS: [i32; 8] = [
    0xB3_31_2C, // red
    0xEB_88_44, // orange
    0xDE_CF_2A, // yellow
    0x41_CD_34, // lime
    0x66_89_D3, // light blue
    0x7B_2F_BE, // purple
    0xD8_81_98, // pink
    0xF0_F0_F0, // white
];

/// The shapes of fireworks.
const LARGE_BALL: i32 = 1;
const CREEPER: i32 = 3;
const BURST: i32 = 4;

impl<F: Flash> Game<'_, F> {
    /// Shows confetti to everyone who is near enough. Lightning makes it nicer.
    #[inline(never)]
    pub(crate) fn throw_confetti(&mut self, at: [f64; 3], is_charged: bool) {
        const GOES_OFF: u8 = 17;
        let id = self.new_id();
        self.news.publish(None, |p| {
            describe_entity(id, ENTITY_FIREWORK_ROCKET, &at, [0.0; 3], [0; 3], 0, p);
        });
        self.news.publish(None, |p| {
            const STACK: [u8; 2] = [8, 7];
            p.varint(SET_ENTITY_DATA);
            p.varint(id);
            p.put(&STACK);
            p.varint(1);
            p.varint(FIREWORK_ROCKET.into());
            p.put(&[1, 0]); // one component more than usual, and none less
            write_fireworks(if is_charged { CREEPER } else { LARGE_BALL }, p);
            p.u8(0xFF); // the end
        });
        self.tell(id as u16, GOES_OFF);
        self.news.publish(None, |p| {
            p.varint(REMOVE_ENTITIES);
            p.varint(1);
            p.varint(id);
        });
    }
}

fn write_fireworks(shape: i32, p: &mut Writer) {
    p.varint(COMPONENT_FIREWORKS);
    p.varint(1); // how long it would fly
    let (half, rest) = COLOURS.split_at(4);
    let bursts = [(shape, half, rest), (BURST, rest, half)];
    p.varint(bursts.len() as i32);
    for (shape, colours, later) in bursts {
        p.varint(shape);
        for colours in [colours, later] {
            p.varint(colours.len() as i32);
            colours.iter().for_each(|&colour| p.i32(colour));
        }
        p.bool(false); // no trail
        p.bool(true); // it twinkles
    }
}
