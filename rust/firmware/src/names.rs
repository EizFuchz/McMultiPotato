//! Announces the board's name and answers questions about it. See [`mc_core::names`] for why.

use embassy_net::{
    Stack,
    udp::{PacketMetadata, UdpSocket},
};
use embassy_time::Timer;
use log::warn;
use mc_core::{
    bytes::Writer,
    names::{GROUP, MAX_PACKET, PORT, announcement, answer},
};

pub async fn serve(stack: Stack<'static>) -> ! {
    if let Err(error) = stack.join_multicast_group(GROUP) {
        warn!("Could not listen for questions about the board's name: {error:?}");
    }
    let (mut rx_packets, mut tx_packets) = ([PacketMetadata::EMPTY; 4], [PacketMetadata::EMPTY; 2]);
    let (mut rx, mut tx) = ([0; 512], [0; 2 * MAX_PACKET]);
    let mut socket = UdpSocket::new(stack, &mut rx_packets, &mut rx, &mut tx_packets, &mut tx);
    socket.bind(PORT).expect("the port is not 0");
    socket.set_hop_limit(Some(255)); // others may ignore the answer without this
    let mut packet = [0; 256];
    let mut announced = None;
    loop {
        stack.wait_config_up().await;
        let Some(config) = stack.config_v4() else {
            continue;
        };
        let address = config.address.address();
        let mut buffer = [0; MAX_PACKET];
        if announced != Some(address) {
            for _ in 0..2 {
                let mut out = Writer::new(&mut buffer);
                announcement(address, &mut out);
                let _ = socket.send_to(out.written(), (GROUP, PORT)).await;
                Timer::after_secs(1).await;
            }
            announced = Some(address);
        }
        // Longer packets come from devices that announce themselves.
        let Ok((len, _)) = socket.recv_from(&mut packet).await else {
            continue;
        };
        let mut out = Writer::new(&mut buffer);
        if answer(&packet[..len], address, &mut out).is_some() {
            let _ = socket.send_to(out.written(), (GROUP, PORT)).await;
        }
    }
}
