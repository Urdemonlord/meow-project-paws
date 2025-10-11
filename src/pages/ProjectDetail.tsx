import { useCallback, useEffect, useState } from "react";
import { useParams, useNavigate } from "react-router-dom";
import { DashboardLayout } from "@/components/layout/DashboardLayout";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Button } from "@/components/ui/button";
import { Badge } from "@/components/ui/badge";
import { supabase } from "@/integrations/supabase/client";
import { useToast } from "@/hooks/use-toast";
import { ArrowLeft, Calendar, User } from "lucide-react";
import ProjectChat from "@/components/project/ProjectChat";
import TeamManagement from "@/components/project/TeamManagement";
import ProjectTimeline from "@/components/project/ProjectTimeline";
import ProjectNotes from "@/components/project/ProjectNotes";
import ProjectAssets from "@/components/project/ProjectAssets";
import ProjectTaskAssignments from "@/components/project/ProjectTaskAssignments";
import { getErrorMessage } from "@/lib/utils";

interface Project {
  id: string;
  name: string;
  description: string | null;
  status: string;
  deadline: string | null;
  start_date: string | null;
  client_name: string | null;
  created_at: string;
  created_by: string;
}

interface Task {
  id: string;
  title: string;
  status: string;
  priority: string;
  deadline: string | null;
}

const ProjectDetail = () => {
  const { id } = useParams();
  const navigate = useNavigate();
  const { toast } = useToast();
  const [project, setProject] = useState<Project | null>(null);
  const [tasks, setTasks] = useState<Task[]>([]);
  const [isLoading, setIsLoading] = useState(true);
  const [currentUserId, setCurrentUserId] = useState<string | null>(null);

  const getCurrentUser = useCallback(async () => {
    const { data: { user } } = await supabase.auth.getUser();
    setCurrentUserId(user?.id || null);
  }, []);

  const fetchProjectDetails = useCallback(async () => {
    try {
      const { data, error } = await supabase
        .from("projects")
        .select("*")
        .eq("id", id)
        .maybeSingle();

      if (error) throw error;
      if (!data) throw new Error("Project not found");
      setProject(data);
    } catch (error: unknown) {
      toast({
        variant: "destructive",
        title: "Error",
        description: getErrorMessage(error),
      });
      navigate("/projects");
    } finally {
      setIsLoading(false);
    }
  }, [id, navigate, toast]);

  const fetchProjectTasks = useCallback(async () => {
    try {
      const { data, error } = await supabase
        .from("tasks")
        .select("id, title, status, priority, deadline")
        .eq("project_id", id)
        .order("created_at", { ascending: false });

      if (error) throw error;
      setTasks(data || []);
    } catch (error: unknown) {
      toast({
        variant: "destructive",
        title: "Error",
        description: getErrorMessage(error),
      });
    }
  }, [id, toast]);

  useEffect(() => {
    if (id) {
      void fetchProjectDetails();
      void fetchProjectTasks();
      void getCurrentUser();
    }
  }, [fetchProjectDetails, fetchProjectTasks, getCurrentUser, id]);

  const getPriorityColor = (priority: string) => {
    switch (priority) {
      case "high":
        return "destructive";
      case "medium":
        return "default";
      default:
        return "secondary";
    }
  };

  if (isLoading) {
    return (
      <DashboardLayout>
        <div className="flex items-center justify-center py-12">
          <div className="animate-spin rounded-full h-12 w-12 border-b-2 border-primary"></div>
        </div>
      </DashboardLayout>
    );
  }

  if (!project) return null;

  return (
    <DashboardLayout>
      <div className="space-y-6">
        <div className="flex items-center gap-4">
          <Button variant="ghost" size="icon" onClick={() => navigate("/projects")}>
            <ArrowLeft className="h-5 w-5" />
          </Button>
          <div className="flex-1">
            <h1 className="text-3xl font-bold glow-text">{project.name}</h1>
            <p className="text-muted-foreground">Project details and tasks</p>
          </div>
          <Badge variant={project.status === "active" ? "default" : "secondary"}>
            {project.status}
          </Badge>
        </div>

        <div className="grid gap-6 md:grid-cols-2">
          <Card className="glass">
            <CardHeader>
              <CardTitle>Project Information</CardTitle>
            </CardHeader>
            <CardContent className="space-y-4">
              {project.description && (
                <div>
                  <p className="text-sm text-muted-foreground mb-1">Description</p>
                  <p>{project.description}</p>
                </div>
              )}
              {project.client_name && (
                <div className="flex items-center gap-2">
                  <User className="h-4 w-4 text-muted-foreground" />
                  <span className="text-sm text-muted-foreground">Client:</span>
                  <span>{project.client_name}</span>
                </div>
              )}
              {project.deadline && (
                <div className="flex items-center gap-2">
                  <Calendar className="h-4 w-4 text-muted-foreground" />
                  <span className="text-sm text-muted-foreground">Deadline:</span>
                  <span>{new Date(project.deadline).toLocaleDateString()}</span>
                </div>
              )}
              <div>
                <span className="text-sm text-muted-foreground">Created:</span>{" "}
                {new Date(project.created_at).toLocaleDateString()}
              </div>
            </CardContent>
          </Card>

          <Card className="glass">
            <CardHeader>
              <div className="flex items-center justify-between gap-4">
                <CardTitle>Tasks ({tasks.length})</CardTitle>
                {tasks.length > 0 && (
                  <Button
                    variant="outline"
                    size="sm"
                    onClick={() =>
                      document
                        .getElementById("task-assignments")
                        ?.scrollIntoView({ behavior: "smooth", block: "start" })
                    }
                  >
                    Kelola Penugasan
                  </Button>
                )}
              </div>
            </CardHeader>
            <CardContent className="space-y-3">
              {tasks.length === 0 ? (
                <p className="text-center text-muted-foreground py-4">
                  No tasks yet for this project
                </p>
              ) : (
                tasks.slice(0, 5).map((task) => (
                  <div
                    key={task.id}
                    className="flex items-center justify-between p-3 rounded-lg bg-card/50"
                  >
                    <div className="flex-1 min-w-0">
                      <p className="font-medium truncate">{task.title}</p>
                      {task.deadline && (
                        <p className="text-xs text-muted-foreground">
                          Due: {new Date(task.deadline).toLocaleDateString()}
                        </p>
                      )}
                    </div>
                    <Badge variant={getPriorityColor(task.priority)} className="ml-2">
                      {task.priority}
                    </Badge>
                  </div>
                ))
              )}
            </CardContent>
          </Card>
        </div>

        <div className="grid gap-6 lg:grid-cols-2 mt-6">
          <TeamManagement
            projectId={id!}
            isCreator={project.created_by === currentUserId}
          />
          <ProjectTimeline
            projectId={id!}
            startDate={project.start_date}
            deadline={project.deadline}
            isCreator={project.created_by === currentUserId}
            onUpdate={fetchProjectDetails}
          />
        </div>
        <div className="mt-6" id="task-assignments">
          <ProjectTaskAssignments
            projectId={id!}
            onAssignmentsChange={fetchProjectTasks}
          />
        </div>

        <div className="grid gap-6 lg:grid-cols-2 mt-6">
          <ProjectNotes projectId={id!} />
          <ProjectAssets projectId={id!} />
        </div>

        <div className="mt-6">
          <ProjectChat projectId={id!} />
        </div>
      </div>
    </DashboardLayout>
  );
};

export default ProjectDetail;
