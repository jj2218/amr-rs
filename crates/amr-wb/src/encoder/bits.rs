//! The serial bit array the encoder writes (`Parm_serial`, vo-amrwbenc `bits.c`): one word
//! per bit, 0 or 1 (the C: -127 or 127), MSB first.

/// A cursor over the output bits (`Word16 **prms`).
pub(crate) struct Serial<'a> {
    out: &'a mut [i16],
    pos: usize,
}

impl<'a> Serial<'a> {
    pub(crate) fn new(out: &'a mut [i16]) -> Self {
        Self { out, pos: 0 }
    }

    /// `Parm_serial`: the `n` low bits of `value`, MSB first.
    pub(crate) fn parm(&mut self, value: i16, n: usize) {
        for k in 0..n {
            self.out[self.pos + k] = value >> (n - 1 - k) & 1;
        }
        self.pos += n;
    }
}
