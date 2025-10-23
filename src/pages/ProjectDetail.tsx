import { useEffect, useMemo } from "react";
import { useParams, useNavigate } from "react-router-dom";
import { DashboardLayout } from "@/components/layout/DashboardLayout";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Button } from "@/components/ui/button";
import { Badge } from "@/components/ui/badge";
import { useToast } from "@/hooks/use-toast";
import { ArrowLeft, Calendar, User } from "lucide-react";
import ProjectChat from "@/components/project/ProjectChat";
import TeamManagement from "@/components/project/TeamManagement";
import ProjectTimeline from "@/components/project/ProjectTimeline";
import ProjectNotes from "@/components/project/ProjectNotes";
import ProjectAssets from "@/components/project/ProjectAssets";
import ProjectTaskAssignments from "@/components/project/ProjectTaskAssignments";
import { getErrorMessage } from "@/lib/utils";
import ProjectKanbanBoard from "@/components/project/ProjectKanbanBoard";
import { useProjectDetail } from "@/hooks/useProjectDetail";
import { useProjectTasks } from "@/hooks/useProjectTasks";
import type { ProjectTask } from "@/hooks/useProjectTasks";
import { useProjectMembers } from "@/hooks/useProjectMembers";
import { useCurrentUserId } from "@/hooks/useCurrentUserId";
import { Skeleton } from "@/components/ui/skeleton";
import { useQueryClient } from "@tanstack/react-query";

const ProjectDetail = () => {
  const { id } = useParams();
  const navigate = useNavigate();
  const { toast } = useToast();
  const queryClient = useQueryClient();

  const {
    data: project,
    isLoading: isProjectLoading,
    error: projectError,
  } = useProjectDetail(id);

  const {
    data: tasks,
    isLoading: isTasksLoading,
  } = useProjectTasks({
    projectId: id ?? null,
    includeProfiles: true,
    orderBy: { column: "created_at", ascending: false },
    enabled: Boolean(id),
  });

  const { data: members } = useProjectMembers(id ?? null);

  const { data: currentUserId } = useCurrentUserId();

  useEffect(() => {
    if (projectError) {
      toast({
        variant: "destructive",
        title: "Error",
        description: getErrorMessage(projectError),
      });
      navigate("/projects");
    }
  }, [projectError, toast, navigate]);

  const taskList: ProjectTask[] = tasks ?? [];
  const memberList = members ?? [];

  const handleTimelineUpdate = () => {
    void queryClient.invalidateQueries({ queryKey: ["projects"] });
  };

  const handleTasksInvalidate = () =>
    Promise.all([
      queryClient.invalidateQueries({ queryKey: ["tasks"] }),
      queryClient.invalidateQueries({ queryKey: ["projects", "stats"] }),
    ]).then(() => undefined);

  const headerBadgeVariant = useMemo(
    () => (project?.status === "active" ? "default" : "secondary"),
    [project?.status]
  );

  const showAssignmentButton = !isTasksLoading && taskList.length > 0;

  if (isProjectLoading) {
    return (
      <DashboardLayout>
        <div className="space-y-4 md:space-y-6">
          <div className="flex items-center gap-2 md:gap-4">
            <Skeleton className="h-10 w-10 rounded-full" />
            <div className="flex-1 space-y-2">
              <Skeleton className="h-8 w-3/4" />
              <Skeleton className="h-4 w-1/2" />
            </div>
            <Skeleton className="h-6 w-20" />
          </div>
          <div className="space-y-4 md:space-y-6">
            <Card className="glass h-full">
              <CardHeader className="pb-3 md:pb-6">
                <Skeleton className="h-6 w-40" />
              </CardHeader>
              <CardContent className="grid gap-3 md:gap-4 md:grid-cols-2">
                {Array.from({ length: 4 }).map((_, index) => (
                  <Skeleton key={`project-info-skeleton-${index}`} className="h-4 w-full" />
                ))}
              </CardContent>
            </Card>
            <Card className="glass h-full flex flex-col">
              <CardHeader className="flex items-center justify-end pb-3 md:pb-6">
                <Skeleton className="h-8 w-28" />
              </CardHeader>
              <CardContent className="flex flex-1 flex-col p-6 pt-0">
                <Skeleton className="h-full min-h-[24rem] w-full rounded-xl" />
              </CardContent>
            </Card>
          </div>
        </div>
      </DashboardLayout>
    );
  }

  if (!project) {
    return null;
  }

  return (
    <DashboardLayout>
      <div className="space-y-4 md:space-y-6">
        <div className="flex items-center gap-2 md:gap-4">
          <Button variant="ghost" size="icon" onClick={() => navigate("/projects")} className="flex-shrink-0">
            <ArrowLeft className="h-5 w-5" />
          </Button>
          <div className="flex-1 min-w-0">
            <h1 className="text-xl md:text-3xl font-bold glow-text truncate">{project.name}</h1>
            <p className="text-xs md:text-sm text-muted-foreground hidden sm:block">Project details and tasks</p>
          </div>
          <Badge variant={headerBadgeVariant} className="flex-shrink-0">
            {project.status}
          </Badge>
        </div>

        <div className="space-y-4 md:space-y-6">
          <Card className="glass h-full">
            <CardHeader className="pb-3 md:pb-6">
              <CardTitle className="text-base md:text-lg">Project Information</CardTitle>
            </CardHeader>
            <CardContent className="grid gap-3 md:gap-4 text-sm md:text-base md:grid-cols-2">
              {project.description && (
                <div className="space-y-1 md:col-span-2">
                  <p className="text-xs md:text-sm text-muted-foreground">Description</p>
                  <p className="text-sm md:text-base leading-relaxed">{project.description}</p>
                </div>
              )}
              {project.client_name && (
                <div className="flex flex-wrap items-center gap-2">
                  <User className="h-3 w-3 md:h-4 md:w-4 text-muted-foreground flex-shrink-0" />
                  <span className="text-xs md:text-sm text-muted-foreground">Client:</span>
                  <span className="text-sm md:text-base truncate">{project.client_name}</span>
                </div>
              )}
              {project.deadline && (
                <div className="flex flex-wrap items-center gap-2">
                  <Calendar className="h-3 w-3 md:h-4 md:w-4 text-muted-foreground flex-shrink-0" />
                  <span className="text-xs md:text-sm text-muted-foreground">Deadline:</span>
                  <span className="text-sm md:text-base">{new Date(project.deadline).toLocaleDateString()}</span>
                </div>
              )}
              <div className="flex flex-wrap items-center gap-2">
                <span className="text-xs md:text-sm text-muted-foreground">Created:</span>
                <span className="text-sm md:text-base">{new Date(project.created_at).toLocaleDateString()}</span>
              </div>
            </CardContent>
          </Card>

          <Card className="glass h-full flex flex-col">
            {showAssignmentButton && (
              <CardHeader className="flex items-center justify-end pb-3 md:pb-6">
                <Button
                  variant="outline"
                  size="sm"
                  className="h-8 md:h-9 text-xs md:text-sm"
                  onClick={() =>
                    document.getElementById("task-assignments")?.scrollIntoView({
                      behavior: "smooth",
                      block: "start",
                    })
                  }
                >
                  <span className="hidden sm:inline">Kelola Penugasan</span>
                  <span className="sm:hidden">Assign</span>
                </Button>
              </CardHeader>
            )}
            <CardContent className={`flex flex-1 flex-col p-6 ${showAssignmentButton ? "pt-0" : ""}`}>
              {isTasksLoading ? (
                <Skeleton className="h-full min-h-[24rem] w-full rounded-xl" />
              ) : (
                <div className="flex-1 min-h-[24rem]">
                  <ProjectKanbanBoard
                    projectId={id!}
                    tasks={taskList}
                    members={memberList}
                    onTasksChange={handleTasksInvalidate}
                  />
                </div>
              )}
            </CardContent>
          </Card>
        </div>

        <div className="grid gap-4 md:gap-6 lg:grid-cols-2 mt-4 md:mt-6">
          <TeamManagement projectId={id!} isCreator={project.created_by === currentUserId} />
          <ProjectTimeline
            projectId={id!}
            startDate={project.start_date}
            deadline={project.deadline}
            isCreator={project.created_by === currentUserId}
            onUpdate={handleTimelineUpdate}
          />
        </div>
        <div className="mt-4 md:mt-6" id="task-assignments">
          <ProjectTaskAssignments projectId={id!} onAssignmentsChange={handleTasksInvalidate} />
        </div>

        <div className="grid gap-4 md:gap-6 lg:grid-cols-2 mt-4 md:mt-6">
          <ProjectNotes projectId={id!} />
          <ProjectAssets projectId={id!} />
        </div>

        <div className="mt-4 md:mt-6">
          <ProjectChat projectId={id!} />
        </div>
      </div>
    </DashboardLayout>
  );
};

export default ProjectDetail;
