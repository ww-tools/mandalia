//! The sign-ins with a program's own sign-in, as the routes use them. The real one runs the
//! program in containers; a test has a stand-in.

use adapters::sign_in::{SignInView, SignIns};
use domain::types::AccountId;
use engine::AdapterError;

pub trait SignInDesk: Send + Sync {
    /// Starts signing in; [`Self::view`] says how it goes.
    fn start(&self, account: &AccountId) -> Result<(), String>;
    fn view(&self, account: &AccountId) -> Option<SignInView>;
    /// Hands the typed code to the program. It is kept nowhere.
    fn enter_code(&self, account: &AccountId, code: &str) -> Result<(), String>;
    fn cancel(&self, account: &AccountId);
    /// Whether the sign-in works now.
    fn probe(&self, account: &AccountId) -> Result<bool, AdapterError>;
}

impl SignInDesk for SignIns {
    fn start(&self, account: &AccountId) -> Result<(), String> {
        SignIns::start(self, account)
    }
    fn view(&self, account: &AccountId) -> Option<SignInView> {
        SignIns::view(self, account)
    }
    fn enter_code(&self, account: &AccountId, code: &str) -> Result<(), String> {
        SignIns::enter_code(self, account, code)
    }
    fn cancel(&self, account: &AccountId) {
        SignIns::cancel(self, account);
    }
    fn probe(&self, account: &AccountId) -> Result<bool, AdapterError> {
        SignIns::probe(self, account)
    }
}
