package forkrelease

import (
	"context"
	"encoding/json"
	"fmt"
	"net/http"
	"sync"
	"time"
)

// The release channel (Config.StreamerChannel): by default the repo's latest release,
// which GitHub never makes a pre-release. On the test channel the newest published
// release with pre-releases counted -- the same rule the app's own Test update channel
// follows.
// Each streamer (sunshine, vibepollo, punktfunk) has its own channel.
var testChannels sync.Map // name -> bool

// releasesURL lists the repo's releases newest first; a variable for tests.
var releasesURL = "https://api.github.com/repos/" + repo + "/releases?per_page=30"

// releaseDownloadPrefix is where a release's assets live, given its tag; a variable for tests.
var releaseDownloadPrefix = "https://github.com/" + repo + "/releases/download/"

// A resolved test release stays in use for a while: the manifest, its signature and the
// archive must all come from the one release even if another is published in between.
const testBaseTTL = 2 * time.Minute

var (
	baseMu     sync.Mutex
	baseCached = map[string]string{}
	baseAt     = map[string]time.Time{}
)

// SetTestChannel selects the test channel for one streamer ("sunshine", "vibepollo",
// "punktfunk").
func SetTestChannel(name string, on bool) {
	testChannels.Store(name, on)
	baseMu.Lock()
	delete(baseCached, name)
	delete(baseAt, name)
	baseMu.Unlock()
}

// TestChannel reports whether the test channel is selected for a streamer.
func TestChannel(name string) bool {
	v, _ := testChannels.Load(name)
	on, _ := v.(bool)
	return on
}

// base is the download prefix of the release a streamer uses now.
func base(ctx context.Context, name string) (string, error) {
	if !TestChannel(name) {
		return baseURL, nil
	}
	baseMu.Lock()
	defer baseMu.Unlock()
	if c := baseCached[name]; c != "" && time.Since(baseAt[name]) < testBaseTTL {
		return c, nil
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, releasesURL, nil)
	if err != nil {
		return "", err
	}
	req.Header.Set("User-Agent", "usbridge-agent-forkrelease")
	req.Header.Set("Accept", "application/vnd.github+json")
	resp, err := httpClient.Do(req)
	if err != nil {
		return "", fmt.Errorf("list releases: %w", err)
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return "", fmt.Errorf("list releases: HTTP %d", resp.StatusCode)
	}
	var releases []struct {
		Tag    string `json:"tag_name"`
		Draft  bool   `json:"draft"`
		Assets []struct {
			Name string `json:"name"`
		} `json:"assets"`
	}
	if err := json.NewDecoder(http.MaxBytesReader(nil, resp.Body, 4<<20)).Decode(&releases); err != nil {
		return "", fmt.Errorf("list releases: %w", err)
	}
	expected := assetForStreamer(name)
	for _, r := range releases {
		if r.Draft || r.Tag == "" {
			continue
		}
		if len(r.Assets) > 0 {
			has := func(n string) bool {
				for _, a := range r.Assets {
					if a.Name == n {
						return true
					}
				}
				return false
			}
			if !has(manifestName) || !has(manifestName+".sig") {
				continue
			}
			if expected != "" && !has(expected) {
				continue
			}
		}
		baseCached[name], baseAt[name] = releaseDownloadPrefix+r.Tag+"/", time.Now()
		return baseCached[name], nil
	}
	return "", fmt.Errorf("list releases: no published release")
}

func assetForStreamer(name string) string {
	switch name {
	case "sunshine":
		return SunshineAssetName()
	case "punktfunk":
		return PunktfunkAssetName()
	case "vibepollo":
		return VibepolloAssetName()
	case "rubylight":
		return RubylightAssetName()
	}
	return ""
}
