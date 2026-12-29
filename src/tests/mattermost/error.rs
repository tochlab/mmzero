use super::*;

#[test]
fn explicit_retry_after_is_not_capped_to_five_seconds() {
    let delay = retry_delay(
        &ApiError::RateLimited {
            retry_after: Some(7),
        },
        1,
    );
    assert!(delay >= Duration::from_secs(7));
}

#[test]
fn rate_limit_beyond_the_wait_budget_is_not_retried() {
    assert!(
        !ApiError::RateLimited {
            retry_after: Some(MAX_RATE_LIMIT_WAIT_SECONDS + 1),
        }
        .is_retryable()
    );
}
