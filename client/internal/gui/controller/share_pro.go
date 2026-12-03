package controller

import (
	"fmt"
	"net/url"
	"runtime"

	"fyne.io/fyne/v2"

	"usbridge-client/internal/api"
	"usbridge-client/internal/gui/i18n"
)

// proPurchaseURL is where Pro is bought (the license manager on the billing site).
const proPurchaseURL = "https://billing.usbridge.io/"

// purchaseLinksAllowed: the App Store and Play builds must not point at a
// purchase outside the store, so on a phone or tablet the app only says what
// Pro includes, never where to buy it. The browser and desktop builds link.
func purchaseLinksAllowed() bool {
	return runtime.GOOS != "android" && runtime.GOOS != "ios"
}

func openProPurchase() {
	u, err := url.Parse(proPurchaseURL)
	if err != nil {
		return
	}
	if app := fyne.CurrentApp(); app != nil {
		_ = app.OpenURL(u)
	}
}

// guestBudgetText is the allowance line on the share dialog.
func guestBudgetText(b api.GuestBudget) string {
	t := i18n.Current
	switch {
	case b.Paid:
		return fmt.Sprintf(t.ShareBudgetPro, b.Used)
	case b.Full():
		return fmt.Sprintf(t.ShareBudgetFull, b.Used, b.Limit)
	}
	return fmt.Sprintf(t.ShareBudgetFree, b.Used, b.Limit)
}

// guestAccessText says how a guest gets in: an e-mail invitation over
// Headscale or the owner's Tailscale, or a local key.
func guestAccessText(g api.Guest) string {
	t := i18n.Current
	switch g.AccessKind() {
	case api.GuestAccessLocal:
		return t.ShareAccessLocal
	case api.GuestAccessTailscale:
		return t.ShareAccessTailscale
	}
	return t.ShareAccessHeadscale
}
