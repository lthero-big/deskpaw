//! 使用 macOS 系统自带的 `NSURLSession` 发 GET 请求（零外部 CLI 依赖）。
//! 证书校验、系统代理与重定向均由系统处理；不写缓存、不带 Cookie 与认证凭据、禁止 HTTPS→HTTP 降级。
use crate::{Error, Http, Result};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, AnyThread, DefinedClass};
use objc2_foundation::{
    ns_string, NSError, NSHTTPCookieAcceptPolicy, NSHTTPURLResponse, NSMutableURLRequest, NSObject,
    NSObjectProtocol, NSOperationQueue, NSString, NSURLRequest, NSURLRequestCachePolicy, NSURLResponse,
    NSURLSession, NSURLSessionConfiguration, NSURLSessionDataDelegate, NSURLSessionDataTask,
    NSURLSessionDelegate, NSURLSessionResponseDisposition, NSURLSessionTask, NSURLSessionTaskDelegate,
    NSURLErrorCannotConnectToHost, NSURLErrorCannotFindHost, NSURLErrorDNSLookupFailed,
    NSURLErrorNetworkConnectionLost, NSURLErrorNotConnectedToInternet, NSURLErrorTimedOut, NSURL,
};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::sync::Mutex;
use std::time::Duration;

pub struct MacHttp {
    idle: Duration,
}

impl MacHttp {
    /// `idle` 是连接、等待响应与相邻数据包之间的最长等待时间。
    pub fn new(idle: Duration) -> Self {
        Self { idle }
    }
}

enum Event {
    Data(Vec<u8>),
    HttpError(u16),
    Downgrade,
    Done(Result<()>),
}

struct DelegateIvars {
    original_https: bool,
    sender: Mutex<Option<SyncSender<Event>>>,
}

define_class!(
    #[unsafe(super = NSObject)]
    #[ivars = DelegateIvars]
    struct SessionDelegate;

    unsafe impl NSObjectProtocol for SessionDelegate {}
    unsafe impl NSURLSessionDelegate for SessionDelegate {}

    unsafe impl NSURLSessionTaskDelegate for SessionDelegate {
        #[unsafe(method(URLSession:task:willPerformHTTPRedirection:newRequest:completionHandler:))]
        unsafe fn will_redirect(
            &self,
            _session: &NSURLSession,
            _task: &NSURLSessionTask,
            _response: &NSHTTPURLResponse,
            request: &NSURLRequest,
            completion_handler: &block2::DynBlock<dyn Fn(*mut NSURLRequest)>,
        ) {
            let target_url = request.URL();
            let target_scheme = target_url
                .as_deref()
                .and_then(|u| u.scheme())
                .map(|s| s.to_string().to_ascii_lowercase());
            if self.ivars().original_https && target_scheme.as_deref() != Some("https") {
                if let Ok(g) = self.ivars().sender.lock() {
                    if let Some(tx) = g.as_ref() {
                        let _ = tx.send(Event::Downgrade);
                    }
                }
                completion_handler.call((std::ptr::null_mut(),));
                return;
            }
            if let Some(url) = target_url {
                let next = build_request(&url);
                let ptr = Retained::as_ptr(&next) as *mut NSURLRequest;
                completion_handler.call((ptr,));
            } else {
                completion_handler.call((std::ptr::null_mut(),));
            }
        }

        #[unsafe(method(URLSession:task:didCompleteWithError:))]
        fn did_complete(
            &self,
            _session: &NSURLSession,
            _task: &NSURLSessionTask,
            error: Option<&NSError>,
        ) {
            let outcome = match error {
                None => Ok(()),
                Some(err) => Err(classify_error(err.code())),
            };
            if let Ok(mut g) = self.ivars().sender.lock() {
                if let Some(tx) = g.take() {
                    let _ = tx.send(Event::Done(outcome));
                }
            }
        }
    }

    unsafe impl NSURLSessionDataDelegate for SessionDelegate {
        #[unsafe(method(URLSession:dataTask:didReceiveResponse:completionHandler:))]
        unsafe fn did_receive_response(
            &self,
            _session: &NSURLSession,
            _data_task: &NSURLSessionDataTask,
            response: &NSURLResponse,
            completion_handler: &block2::DynBlock<dyn Fn(NSURLSessionResponseDisposition)>,
        ) {
            if let Some(http) = response.downcast_ref::<NSHTTPURLResponse>() {
                let status = http.statusCode();
                if status != 200 {
                    if let Ok(mut g) = self.ivars().sender.lock() {
                        if let Some(tx) = g.take() {
                            let _ = tx.send(Event::HttpError(status as u16));
                        }
                    }
                    completion_handler.call((NSURLSessionResponseDisposition::Cancel,));
                    return;
                }
            }
            completion_handler.call((NSURLSessionResponseDisposition::Allow,));
        }

        #[unsafe(method(URLSession:dataTask:didReceiveData:))]
        fn did_receive_data(
            &self,
            _session: &NSURLSession,
            data_task: &NSURLSessionDataTask,
            data: &objc2_foundation::NSData,
        ) {
            let bytes = data.to_vec();
            if bytes.is_empty() {
                return;
            }
            let send_ok = if let Ok(g) = self.ivars().sender.lock() {
                g.as_ref().is_some_and(|tx| tx.send(Event::Data(bytes)).is_ok())
            } else {
                false
            };
            if !send_ok {
                data_task.cancel();
            }
        }
    }
);

impl SessionDelegate {
    fn new(original_https: bool, tx: SyncSender<Event>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(DelegateIvars { original_https, sender: Mutex::new(Some(tx)) });
        unsafe { msg_send![super(this), init] }
    }
}

fn build_request(url: &NSURL) -> Retained<NSMutableURLRequest> {
    let req = NSMutableURLRequest::initWithURL(NSMutableURLRequest::alloc(), url);
    req.setHTTPMethod(ns_string!("GET"));
    req.setCachePolicy(NSURLRequestCachePolicy::ReloadIgnoringLocalCacheData);
    req.setHTTPShouldHandleCookies(false);
    req.setValue_forHTTPHeaderField(Some(ns_string!("updater")), ns_string!("User-Agent"));
    req.setValue_forHTTPHeaderField(Some(ns_string!("*/*")), ns_string!("Accept"));
    req.setValue_forHTTPHeaderField(Some(ns_string!("")), ns_string!("Accept-Language"));
    req.setValue_forHTTPHeaderField(Some(ns_string!("identity")), ns_string!("Accept-Encoding"));
    req
}

fn classify_error(code: isize) -> Error {
    match code {
        c if c == NSURLErrorTimedOut => Error::Timeout,
        c if c == NSURLErrorNotConnectedToInternet
            || c == NSURLErrorCannotFindHost
            || c == NSURLErrorCannotConnectToHost
            || c == NSURLErrorDNSLookupFailed =>
        {
            Error::Offline
        }
        c if c == NSURLErrorNetworkConnectionLost => Error::Interrupted,
        c => Error::Network(c.unsigned_abs() as u32),
    }
}

impl Http for MacHttp {
    fn get(&self, url: &str, sink: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<()> {
        let original_https = match url.split_once("://") {
            Some(("https", _)) => true,
            Some(("http", _)) => false,
            _ => return Err(Error::BadConfig("只支持 http 和 https")),
        };
        let ns_url = NSURL::URLWithString(&NSString::from_str(url)).ok_or(Error::BadConfig("下载地址无效"))?;

        let config = NSURLSessionConfiguration::ephemeralSessionConfiguration();
        config.setRequestCachePolicy(NSURLRequestCachePolicy::ReloadIgnoringLocalCacheData);
        config.setHTTPShouldSetCookies(false);
        config.setHTTPCookieAcceptPolicy(NSHTTPCookieAcceptPolicy::Never);
        config.setURLCache(None);
        config.setTimeoutIntervalForRequest(self.idle.as_secs_f64().max(0.5));
        config.setTimeoutIntervalForResource(3600.0);

        let queue = NSOperationQueue::new();
        queue.setMaxConcurrentOperationCount(1);

        let (tx, rx) = mpsc::sync_channel::<Event>(8);
        let delegate = SessionDelegate::new(original_https, tx);
        let session = unsafe {
            NSURLSession::sessionWithConfiguration_delegate_delegateQueue(
                &config,
                Some(ProtocolObject::from_ref(&*delegate)),
                Some(&queue),
            )
        };

        struct Guard {
            session: Retained<NSURLSession>,
        }
        impl Drop for Guard {
            fn drop(&mut self) {
                self.session.invalidateAndCancel();
            }
        }
        let _guard = Guard { session: session.clone() };

        let req = build_request(&ns_url);
        let task = session.dataTaskWithRequest(&req);
        task.resume();

        let idle_wait = self.idle.max(Duration::from_millis(500));
        loop {
            match rx.recv_timeout(idle_wait) {
                Ok(Event::Data(bytes)) => {
                    if let Err(err) = sink(&bytes) {
                        task.cancel();
                        return Err(err);
                    }
                }
                Ok(Event::HttpError(code)) => {
                    task.cancel();
                    return Err(Error::Http(code));
                }
                Ok(Event::Downgrade) => {
                    task.cancel();
                    return Err(Error::BadConfig("不允许从 https 跳转到 http"));
                }
                Ok(Event::Done(result)) => return result,
                Err(RecvTimeoutError::Timeout) => {
                    task.cancel();
                    return Err(Error::Timeout);
                }
                Err(RecvTimeoutError::Disconnected) => return Err(Error::Interrupted),
            }
        }
    }
}
