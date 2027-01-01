# smbcloud-ascapi-iap

App Store Connect in-app purchases (the v2 `inAppPurchases` resource): create a
product, add its per-locale display name and description, set its price and the
territories it is sold in, and upload the screenshot App Review asks for.

Extension traits on `smbcloud_ascapi_core::Client`; import `prelude::*`.
Auto-renewable subscriptions are covered too: localizations of the subscription
and its group, prices (Apple's equalized point in every territory, set in one
request), the App Review note and screenshot, and the promotional image.
Creating a subscription or a group is not.
