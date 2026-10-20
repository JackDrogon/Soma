use super::customize_item::CustomizeScope;
use super::customize_owner::CustomizeOwner;

/// Display scope paired with the non-owning store identity from which its option/environment rows are resolved.
pub(super) type CustomizeScopeOwner = (CustomizeScope, CustomizeOwner);
