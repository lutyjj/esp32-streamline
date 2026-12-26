//! The randomness seam every secret-minting module draws from.
//!
//! `streamline-firmware` implements it over the hardware RNG; tests script it.

pub trait RandomBytes {
    fn fill(&mut self, output: &mut [u8]);
}
