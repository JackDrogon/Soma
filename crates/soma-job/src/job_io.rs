use soma_id::identity::JobId;
use soma_runtime::io_context::IoContext;
use soma_runtime::io_resources::io_resources::IoResources;

use crate::job::JobNotifications;
use crate::job_launch::{JobLaunch, JobLaunchPermit, launch};
use crate::job_registry::JobRegistry;
use crate::job_transport::JobEventSender;

/// Borrows job owners beside the runtime facilities their launch and transports need.
pub struct JobIo<'a> {
    io: IoContext<'a>,
    jobs: &'a mut JobRegistry,
    job_events: &'a JobEventSender,
}

impl<'a> JobIo<'a> {
    /// Assembles job borrows around their runtime block without retaining a role root.
    pub fn new(io: IoContext<'a>, jobs: &'a mut JobRegistry, job_events: &'a JobEventSender) -> Self {
        Self {
            io,
            jobs,
            job_events,
        }
    }

    /// Borrows the nested runtime facilities for a narrower operation.
    pub fn io(&mut self) -> &mut IoContext<'a> {
        &mut self.io
    }

    /// Borrows live job owners; no registry borrow may survive a job callback.
    pub fn jobs(&self) -> &JobRegistry {
        self.jobs
    }

    /// Exclusively borrows job owners for updates outside job callbacks.
    pub fn jobs_mut(&mut self) -> &mut JobRegistry {
        self.jobs
    }

    /// Splits job state from its transport resources for callback-free lifecycle steps.
    pub fn jobs_and_resources(&mut self) -> (&mut JobRegistry, &mut IoResources) {
        (
            self.jobs,
            self.io
                .resources_mut(),
        )
    }

    /// Transfers admitted launch facts without retaining a domain borrow in the task.
    pub fn launch_job(
        &mut self,
        permit: JobLaunchPermit,
        input: JobLaunch<'_>,
        notifications: JobNotifications,
    ) -> Option<JobId> {
        let (resources, data, tasks) = self
            .io
            .task_parts();
        launch(
            self.jobs,
            resources,
            permit,
            input,
            notifications,
            (data, self.job_events),
            |resources, metadata, transport| {
                IoContext::try_spawn_io_task(resources, tasks, metadata, transport.run()).map(|_| ())
            },
        )
    }
}
