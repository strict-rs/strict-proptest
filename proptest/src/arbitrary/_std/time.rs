//-
// Copyright 2017, 2018, 2026 The proptest developers
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// http://www.apache.org/licenses/LICENSE-2.0> or the MIT license
// <LICENSE-MIT or http://opensource.org/licenses/MIT>, at your
// option. This file may not be copied, modified, or distributed
// except according to those terms.

//! Arbitrary implementations for `std::time`.

use core::ops::Range;
use std::time::Duration;
use std::time::Instant;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use crate::arbitrary::SMapped;
use crate::arbitrary::any;
use crate::num;
use crate::strategy::statics;
use crate::strategy::statics::static_map;

arbitrary!(Duration, SMapped<(u64, u32), Self>;
    static_map(any::<(u64, u32)>(), |(secs, nanos)| {
        let fraction = Duration::from_nanos(u64::from(nanos));
        // Discard only a carry that would overflow the generated seconds.
        let seconds = secs.checked_add(fraction.as_secs()).unwrap_or(secs);
        Duration::new(seconds, fraction.subsec_nanos())
    })
);

// Instant::now() "never" returns the same Instant, so no shrinking may occur!
arbitrary!(Instant; Self::now());

arbitrary!(
    // We can't use `any::<Duration>()` because the addition to `SystemTime`
    // can overflow and panic. To be conservative, we only allow seconds to go
    // to i32::MAX since a certain popular OS still uses `i32` to represent the
    // seconds counter.
    SystemTime, statics::Map<(num::i32::Any, Range<u32>),
                             fn ((i32, u32)) -> SystemTime>;
    static_map((num::i32::ANY, 0..1_000_000_000_u32),
                |(sec, ns)| {
                    let duration =
                        Duration::new(u64::from(sec.unsigned_abs()), ns);
                    if sec >= 0 {
                        UNIX_EPOCH.checked_add(duration).unwrap_or(UNIX_EPOCH)
                    } else {
                        UNIX_EPOCH.checked_sub(duration).unwrap_or(UNIX_EPOCH)
                    }
                })
);

#[cfg(test)]
mod test {
  use core::fmt;

  use strict_test_support::ensure_that;

  use super::*;
  use crate::std_facade::Box;
  use crate::std_facade::Vec;
  use crate::strategy::Strategy as _;
  use crate::strategy::ValueTree as _;
  use crate::test_runner::RngAlgorithm;
  use crate::test_runner::TestRng;
  use crate::test_runner::TestRunner;
  use crate::test_runner::runner_test_config;

  no_panic_test!(
      duration => Duration,
      instant  => Instant,
      system_time => SystemTime
  );

  #[test]
  fn duration_keeps_the_fraction_when_a_carry_overflows() -> Result<(), impl fmt::Debug> {
    let inputs = [
      (9_u64, 1_500_000_000_u32, Duration::new(10, 500_000_000)),
      (u64::MAX.saturating_sub(4), u32::MAX, Duration::new(u64::MAX, 294_967_295)),
      (
        u64::MAX.saturating_sub(3),
        u32::MAX,
        Duration::new(u64::MAX.saturating_sub(3), 294_967_295),
      ),
      (u64::MAX, u32::MAX, Duration::new(u64::MAX, 294_967_295)),
    ];
    let cases = inputs.map(|(secs, nanos, expected)| {
      let seed: Vec<_> = secs.to_le_bytes().into_iter().chain(nanos.to_le_bytes()).collect();
      let mut runner = TestRunner::new_with_rng(runner_test_config(), TestRng::from_seed(RngAlgorithm::PassThrough, &seed));
      let actual = any::<Duration>().new_tree(&mut runner).map(|tree| tree.current());
      (secs, nanos, actual, expected)
    });
    ensure_that(cases, "only representable carries advance the seconds", |observed| {
      observed.iter().all(|case| case.2.as_ref() == Ok(&case.3))
    })
    .map_err(Box::new)
    .map(drop)
  }
}
