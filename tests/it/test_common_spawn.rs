//! The retry of a busy exec (T-428): `common::spawn::retry_with` gives up at its limit and returns
//! the last error, retries only a busy error, and returns any other error at once.

use crate::common::spawn::{is_busy, retry_with};
use std::cell::Cell;
use std::io;
use std::time::Duration;

fn busy() -> io::Error {
    io::Error::from_raw_os_error(26)
}

#[test]
fn a_busy_exec_that_clears_is_retried_until_it_succeeds() {
    let calls = Cell::new(0);
    let r: io::Result<&str> = retry_with(
        Duration::ZERO,
        10,
        || {
            calls.set(calls.get() + 1);
            if calls.get() <= 2 {
                Err(busy())
            } else {
                Ok("ran")
            }
        },
        is_busy,
    );
    assert_eq!(r.unwrap(), "ran");
    assert_eq!(calls.get(), 3, "two busy tries, then the success");
}

#[test]
fn any_other_error_is_returned_at_once_without_a_retry() {
    let calls = Cell::new(0);
    let r: io::Result<()> = retry_with(
        Duration::ZERO,
        10,
        || {
            calls.set(calls.get() + 1);
            Err(io::Error::from(io::ErrorKind::NotFound))
        },
        is_busy,
    );
    assert_eq!(r.unwrap_err().kind(), io::ErrorKind::NotFound);
    assert_eq!(calls.get(), 1);
}

#[test]
fn a_busy_exec_that_never_clears_gives_up_at_the_limit() {
    let calls = Cell::new(0);
    let r: io::Result<()> = retry_with(
        Duration::ZERO,
        10,
        || {
            calls.set(calls.get() + 1);
            Err(busy())
        },
        is_busy,
    );
    assert_eq!(r.unwrap_err().raw_os_error(), Some(26), "the busy error is returned");
    assert_eq!(calls.get(), 10, "the limit is the number of attempts");
}
