use soma_kernel::identity::JobId;
use soma_runtime::io_context::IoContext;
use soma_runtime::io_resources::io_resources::IoResources;

use crate::job::JobNotifications;
use crate::job_launch::{JobLaunch, JobLaunchFailure, JobLaunchPermit, launch};
use crate::job_registry::JobRegistry;
use crate::job_transport::JobEventSender;
use crate::process::Process;

/// Borrows process owners beside the runtime facilities needed for role and job operations.
pub struct ProcessIo<'a> {
    io: IoContext<'a>,
    process: &'a mut Process,
    jobs: &'a mut JobRegistry,
    job_events: &'a JobEventSender,
}

impl<'a> ProcessIo<'a> {
    /// Assembles process borrows around their runtime block without retaining a role root.
    pub fn new(
        io: IoContext<'a>,
        process: &'a mut Process,
        jobs: &'a mut JobRegistry,
        job_events: &'a JobEventSender,
    ) -> Self {
        Self {
            io,
            process,
            jobs,
            job_events,
        }
    }

    /// Borrows the nested runtime facilities for a narrower operation.
    pub fn io(&mut self) -> &mut IoContext<'a> {
        &mut self.io
    }

    /// Borrows the process role for this synchronous operation.
    pub fn process(&mut self) -> &mut Process {
        self.process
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
    ) -> Result<JobId, JobLaunchFailure> {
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
