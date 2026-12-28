//-
// Copyright 2024, 2026 The proptest developers
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// http://www.apache.org/licenses/LICENSE-2.0> or the MIT license
// <LICENSE-MIT or http://opensource.org/licenses/MIT>, at your
// option. This file may not be copied, modified, or distributed
// except according to those terms.

#[cfg(feature = "handle-panics")]
mod internal {
  //! Thread-scoped suppression of the process panic hook.
  //!
  //! The first call to `suppress_panic_hook` installs a dispatching panic
  //! hook process-wide and records the hook it replaced. While a thread has
  //! suppression active the dispatcher drops the panic report for panics
  //! raised on that thread; otherwise it forwards to the recorded hook. This
  //! lets the runner silence the intermediate backtraces printed while
  //! shrinking without touching the unwind (the panic is still caught by
  //! `catch_unwind` in the runner) and without affecting panics on any other
  //! thread or outside a scope.
  use std::cell::Cell;
  use std::panic::set_hook;
  use std::panic::take_hook;
  use std::sync::Once;
  use std::thread_local;

  use crate::std_facade::Box;

  thread_local! {
      /// Whether panic reports raised on the current thread are currently
      /// being suppressed. Held `true` only for the duration of a
      /// `suppress_panic_hook` body.
      static SUPPRESSED: Cell<bool> = const { Cell::new(false) };
  }

  /// Install one dispatcher shared by all runners and threads.
  static INSTALL: Once = Once::new();

  /// Another thread can call the dispatcher as soon as `set_hook` publishes it.
  /// Capture the previous hook before publication so forwarding is always ready.
  #[allow(
    clippy::single_call_fn,
    reason = "separate process-wide hook installation from each thread's suppression scope"
  )]
  fn install_dispatcher() {
    let previous = take_hook();
    set_hook(Box::new(move |panic_info| {
      if !SUPPRESSED.get() {
        previous(panic_info);
      }
    }));
  }

  /// Restores the current thread's suppression flag to a saved value when
  /// dropped, so the flag is reset even if the guarded body unwinds.
  struct RestoreSuppression(bool);

  impl Drop for RestoreSuppression {
    fn drop(&mut self) {
      SUPPRESSED.set(self.0);
    }
  }

  /// Runs `body` with panic reports raised on the current thread suppressed.
  ///
  /// A panic inside `body` still unwinds normally (and is caught by the
  /// caller); only its stderr report is silenced. The previous flag value is
  /// restored on the way out, including on unwind, so nested scopes and
  /// other threads are unaffected.
  ///
  /// # Returns
  /// `body`'s return value.
  pub(in crate::test_runner) fn suppress_panic_hook<R>(body: impl FnOnce() -> R) -> R {
    INSTALL.call_once(install_dispatcher);
    let previous = SUPPRESSED.replace(true);
    let _restore = RestoreSuppression(previous);
    body()
  }

  #[cfg(test)]
  mod test {
    use core::fmt;
    use std::cell::Cell;
    use std::panic;
    use std::thread;

    use strict_test_support::ComparisonFailure;
    use strict_test_support::ensure_eq;
    use strict_test_support::ensure_that;

    use super::SUPPRESSED;
    use super::suppress_panic_hook;
    use crate::std_facade::Box;

    /// Complete same-type comparison at a terminal test boundary.
    type Comparison<T> = Result<(), ComparisonFailure<T, T>>;

    #[test]
    fn returns_body_value_and_clears_suppression() -> Comparison<(u8, bool)> {
      let produced = suppress_panic_hook(|| 7_u8);
      ensure_eq(
        (produced, SUPPRESSED.get()),
        (7, false),
        "the body value passes through and suppression is cleared",
      )
      .map(drop)
    }

    #[test]
    fn nested_scopes_restore_the_outer_flag() -> Comparison<[bool; 3]> {
      let active_inside = Cell::new(false);
      let active_after_inner = Cell::new(false);
      suppress_panic_hook(|| {
        active_inside.set(SUPPRESSED.get());
        suppress_panic_hook(|| ());
        active_after_inner.set(SUPPRESSED.get());
      });
      ensure_eq(
        [active_inside.get(), active_after_inner.get(), SUPPRESSED.get()],
        [true, true, false],
        "nested scopes restore their caller's suppression state",
      )
      .map(drop)
    }

    /// Carry the suppression state out of an unwind without invoking the process hook.
    fn unwind_in_scope(tag: u8) -> thread::Result<()> {
      panic::catch_unwind(|| suppress_panic_hook(|| panic::resume_unwind(Box::new((tag, SUPPRESSED.get())))))
    }

    #[test]
    fn unwind_restores_each_scope_and_preserves_the_payload() -> Result<(), impl fmt::Debug> {
      let (inner, outer_active) = suppress_panic_hook(|| (unwind_in_scope(17), SUPPRESSED.get()));
      let outer = unwind_in_scope(23);
      ensure_that(
        (inner, outer_active, outer, SUPPRESSED.get()),
        "the inner unwind restores suppression and the outer unwind restores reporting",
        |observed| {
          observed
            .0
            .as_ref()
            .is_err_and(|payload| payload.downcast_ref::<(u8, bool)>() == Some(&(17, true)))
            && observed.1
            && observed
              .2
              .as_ref()
              .is_err_and(|payload| payload.downcast_ref::<(u8, bool)>() == Some(&(23, true)))
            && !observed.3
        },
      )
      .map(drop)
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn suppression_is_local_to_the_calling_thread() -> Result<(), impl fmt::Debug> {
      let observation = suppress_panic_hook(|| {
        let child = thread::Builder::new().spawn(|| SUPPRESSED.get()).map(thread::JoinHandle::join);
        (SUPPRESSED.get(), child)
      });
      ensure_that(observation, "another thread still reports panics", |observed| {
        matches!(*observed, (true, Ok(Ok(false))))
      })
      .map(drop)
    }
  }
}

#[cfg(not(feature = "handle-panics"))]
mod internal {
  //! No-op suppression used when `handle-panics` is disabled: the body runs
  //! unchanged and the default panic hook still prints.

  /// Runs `body` unchanged; panic reports are not suppressed.
  ///
  /// # Returns
  /// `body`'s return value.
  pub(in crate::test_runner) fn suppress_panic_hook<R>(body: impl FnOnce() -> R) -> R {
    body()
  }
}

pub(super) use internal::suppress_panic_hook;
