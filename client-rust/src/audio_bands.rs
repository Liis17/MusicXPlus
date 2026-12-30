pub const BANDS: usize = 10;
// The largest boost or cut of one band, in decibels.
pub const MAX_GAIN: f64 = 12.;
pub const FREQUENCIES: [f64; BANDS] = [
    32., 64., 125., 250., 500., 1000., 2000., 4000., 8000., 16000.,
];
