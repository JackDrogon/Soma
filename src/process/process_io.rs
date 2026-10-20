use std::sync::Arc;

use crate::kernel::identity::JobId;
use crate::process::job_launch::{JobLaunch, JobLaunchPermit, launch};
use crate::process::{JobEventSender, JobLaunchFailure, JobNotifications, JobRegistry, Process};
use crate::runtime::{EndpointReadyQueue, IoContext, IoResources};

/// Borrows process owners beside the runtime facilities needed for peer and job operations.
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

    /// Borrows the role's peer/process table for this synchronous operation.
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

    /// Splits the peer owner, resource table and readiness route at connection admission.
    pub fn process_resources_and_peer_ready(
        &mut self,
    ) -> (&mut Process, &mut IoResources, &Arc<EndpointReadyQueue>) {
        let (resources, ready) = self
            .io
            .resources_and_peer_ready();
        (self.process, resources, ready)
    }

    /// Transfers admitted launch facts without retaining a domain borrow in the task.
    pub fn launch_job(
        &mut self,
        permit: JobLaunchPermit,
        input: JobLaunch<'_>,
        notifications: JobNotifications,
    ) -> std::result::Result<JobId, JobLaunchFailure> {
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
