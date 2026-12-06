package forkrelease

import (
	"context"
	"net/http"
	"net/http/httptest"
	"testing"
)

func TestBaseFollowsTheChannel(t *testing.T) {
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		// Newest first, as GitHub lists them: a draft, then a pre-release, then the release.
		_, _ = w.Write([]byte(`[{"tag_name":"v9-draft","draft":true},{"tag_name":"v8-pre","prerelease":true},{"tag_name":"v7"}]`))
	}))
	defer srv.Close()
	oldList, oldPrefix := releasesURL, releaseDownloadPrefix
	releasesURL, releaseDownloadPrefix = srv.URL, "https://example.test/dl/"
	defer func() { releasesURL, releaseDownloadPrefix = oldList, oldPrefix; SetTestChannel("sunshine", false) }()

	SetTestChannel("sunshine", false)
	if got, err := base(context.Background(), "sunshine"); err != nil || got != baseURL {
		t.Fatalf("release channel: base = %q, %v; want %q", got, err, baseURL)
	}
	SetTestChannel("sunshine", true)
	got, err := base(context.Background(), "sunshine")
	if err != nil || got != "https://example.test/dl/v8-pre/" {
		t.Fatalf("test channel: base = %q, %v; want the newest published release, pre-releases included", got, err)
	}
}
