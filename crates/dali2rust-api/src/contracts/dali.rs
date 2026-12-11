use dali2rust_domain::dali::types::DaliAddress;

pub fn wire_address_from_short(short_addr: u8) -> Option<u8> {
    DaliAddress::short(short_addr)
        .ok()
        .map(|a| a.encode_address_byte())
}
