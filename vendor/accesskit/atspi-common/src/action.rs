use serde::{Deserialize, Serialize};
use zbus::Type;

/// An action which may be triggered through the accessibility API.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Action {
	/// The name of the action
	pub name: String,
	/// Description of the action
	pub description: String,
	// TODO: should be an enum/stricter type; this is why it's in its own file.
	/// The keybinding(s) used to trigger it (without the AT).
	pub keybinding: String,
}

#[cfg(test)]
mod test {
	use super::Action;
	use zbus::Type;
	#[test]
	fn validate_action_signature() {
		assert_eq!(<Action as Type>::SIGNATURE.to_string(), "(sss)");
	}
}
