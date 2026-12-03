//! Disposable pattern for mc-rpc (adapted from atom's event-kit)
//!
//! Every subscription returns a Disposable for cleanup.

/// A disposable resource that can be disposed
pub trait Disposable: Send + Sync {
    fn dispose(&self);
}

/// A disposable that does nothing
pub struct NoopDisposable;

impl Disposable for NoopDisposable {
    fn dispose(&self) {}
}

/// A disposable that calls a callback on drop
pub struct CallbackDisposable<F: Fn() + Send + Sync> {
    callback: Option<F>,
}

impl<F: Fn() + Send + Sync> Disposable for CallbackDisposable<F> {
    fn dispose(&self) {
        if let Some(ref cb) = self.callback {
            cb();
        }
    }
}

impl<F: Fn() + Send + Sync> CallbackDisposable<F> {
    pub fn new(callback: F) -> Self {
        Self {
            callback: Some(callback),
        }
    }
}

/// A collection of disposables that can be disposed together
pub struct CompositeDisposable {
    items: Vec<Box<dyn Disposable>>,
}

impl CompositeDisposable {
    pub fn new() -> Self {
        Self { items: Vec::new() }
    }

    pub fn add(&mut self, disposable: impl Disposable + 'static) {
        self.items.push(Box::new(disposable));
    }

    pub fn clear(&mut self) {
        // Dispose all items in reverse order
        while let Some(item) = self.items.pop() {
            item.dispose();
        }
    }
}

impl Drop for CompositeDisposable {
    fn drop(&mut self) {
        self.clear();
    }
}

impl Default for CompositeDisposable {
    fn default() -> Self {
        Self::new()
    }
}
