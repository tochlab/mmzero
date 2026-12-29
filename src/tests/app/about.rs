use super::*;

#[test]
fn affiliation_notice_disclaims_connection_to_the_vendor() {
    assert!(AFFILIATION_NOTICE.contains("independent"));
    assert!(AFFILIATION_NOTICE.contains("not affiliated"));
    assert!(AFFILIATION_NOTICE.contains("not a Mattermost product"));
    assert!(AFFILIATION_NOTICE.contains("Mattermost, Inc."));
    assert!(AFFILIATION_NOTICE.contains("trademark"));
}
