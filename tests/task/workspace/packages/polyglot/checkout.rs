use std::env;

fn main() {
    for arg in env::args().skip(1) {
        let subtotal: u32 = arg.parse().unwrap();
        let tax = (subtotal * 8 + 50) / 100;
        println!("{subtotal},{},{tax}", subtotal + tax);
    }
}
