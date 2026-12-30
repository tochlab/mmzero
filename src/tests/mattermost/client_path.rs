use super::*;

#[test]
fn path_segment_encodes_traversal_and_delimiters() {
    assert_eq!(path_segment("."), "%2E");
    assert_eq!(path_segment(".."), "%2E%2E");
    assert_eq!(path_segment("../users/me"), "..%2Fusers%2Fme");
    assert_eq!(path_segment("id?foo=1#bar"), "id%3Ffoo%3D1%23bar");
    assert_eq!(path_segment("abc123_-~"), "abc123_-~");
}

#[test]
fn endpoint_rejects_paths_escaping_api_base() {
    let client = ApiClient::new("https://chat.example.org/mattermost").unwrap();
    assert!(client.endpoint("posts/abc").is_ok());
    assert!(client.endpoint("../../etc/passwd").is_err());
    assert!(
        client
            .endpoint("https://evil.example/api/v4/posts")
            .is_err()
    );
    assert!(client.endpoint("posts/abc?injected=1").is_err());
    assert!(client.endpoint("posts/abc#frag").is_err());
    assert!(client.endpoint(&FileVariant::Preview.path("../me")).is_ok());
    assert!(client.endpoint(&FileVariant::Preview.path(".")).is_err());
    assert!(client.endpoint(&FileVariant::Preview.path("..")).is_err());
}
