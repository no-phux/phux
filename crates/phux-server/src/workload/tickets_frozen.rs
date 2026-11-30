
#[test]
fn enrollment_tickets() {
    phux_frozen::json::<super::TicketFile>("enrollment-tickets").check();
}
