# Edge Delivery

ARCH_NODE:Edge Delivery

Optional public HTTP routing to validated loopback upstreams and optional certificate management. Owns generated proxy configuration, not external DNS or the underlying package. One selected provider per host, or no provider. Unplug removes owned native integration but retains desired routes for later reattachment. A shared route manager coordinates provider-specific activation and recovery; applications need not be HTTP services.

ARCH_REFERENCE:Application Management

Routes to explicitly registered applications without changing their runtime.

ARCH_REFERENCE:Host Bootstrap

Uses separately installed optional modules.

Saved routes constrain application removal even while unplugged. Bootstrap selects optional providers; full purge removes only owned native integration before deleting managed state.
