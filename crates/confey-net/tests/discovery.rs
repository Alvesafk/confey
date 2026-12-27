// SPDX-License-Identifier: GPL-3.0-or-later

use std::time::Duration;

use confey_net::Identity;
use confey_net::discovery::{Advertiser, browse};

#[test]
#[ignore = "needs working multicast on the local machine"]
fn advertised_host_is_discovered() {
    let host = Identity::generate().unwrap();
    let _advertiser = Advertiser::start("confey-test", 45678, &host.public()).unwrap();

    let found = browse(Duration::from_secs(5)).unwrap();
    let ours = found
        .iter()
        .find(|h| h.fingerprint == host.public().fingerprint())
        .expect("advertised host is discovered");
    assert_eq!(ours.name, "confey-test");
    assert!(ours.addrs.iter().all(|a| a.port() == 45678));
    assert!(!ours.addrs.is_empty());
}
